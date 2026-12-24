use std::time::Duration;

use super::control::Core;
use super::pipeline::Pipeline;
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::error::{EngineError, Result};
use crate::events::{ALERT_REPLAY_RESTARTED, EngineEvent, EngineState, Localized, Severity};

pub(super) const RECOVERY_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
];

impl Core {
    pub(super) fn capture_broke(
        &mut self,
        error: EngineError,
        delays: &[Duration],
        start: impl FnMut(&mut Self) -> Result<()>,
    ) {
        tracing::error!(%error, "capture interrompue");
        // Arming here would start the replay in place of the calibration, which fails at its end.
        if let Some(pending) = self.calibration.as_mut() {
            pending.cut = Some(error);
            self.pause_capture();
            return;
        }
        let recording = self
            .recording
            .as_ref()
            .map(|recording| recording.replay_was_armed);
        let left = self.tries.left(delays);
        let last = if error.is_transient() && !left.is_empty() {
            self.recover(error, left, start)
        } else {
            Err(error)
        };
        if let Err(error) = last {
            self.give_up(&error, recording);
        }
    }

    // Only what the user had started is said to be over.
    fn give_up(&mut self, error: &EngineError, recording: Option<bool>) {
        tracing::error!(%error, ?recording, "capture abandonnée");
        self.emit(EngineEvent::AlertCleared {
            code: "encoder_reset",
        });
        if recording.is_some() {
            self.recording_failed(error);
        }
        if recording != Some(false) {
            self.alert(
                Severity::Error,
                Localized::new("replay_stopped").with("reason", error.localized()),
                format!("Le replay s'est arrêté : {error}. Réarme-le quand la source est de nouveau disponible."),
            );
        }
        self.say_the_clip_is_cut(error);
        self.disarm();
    }

    fn say_the_clip_is_cut(&mut self, error: &EngineError) {
        if self.cuts_a_clip() {
            self.alert(
                Severity::Error,
                Localized::new("clip_cut_short").with("reason", error.localized()),
                format!("Clip arrêté avant la fin : {error}. Le début est gardé."),
            );
        }
    }

    pub(super) fn cuts_a_clip(&self) -> bool {
        self.pipeline.as_ref().is_some_and(Pipeline::cuts_a_clip)
    }

    pub(super) fn recover(
        &mut self,
        error: EngineError,
        delays: &[Duration],
        start: impl FnMut(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let recording = self
            .recording
            .as_ref()
            .map(|recording| recording.replay_was_armed);
        if recording.is_some() || self.cuts_a_clip() || !self.slept_past_the_replay(&error) {
            self.alert(
                Severity::Warning,
                Localized::new("encoder_reset").with("reason", error.localized()),
                format!("La capture s'est interrompue ({error}) : PalaClips la relance, les secondes en mémoire sont perdues. Un enregistrement en cours continue dans un nouveau fichier."),
            );
        }
        self.say_the_clip_is_cut(&error);
        // The state stays "recording" through the cut: a stop asked meanwhile must not be a start.
        self.pause_capture();
        self.start_after(error, delays, start)
            .inspect_err(|_| self.changed_to(EngineState::Idle))?;
        match recording {
            Some(replay_was_armed) => self.record_again(replay_was_armed),
            None => self.changed_to(EngineState::ReplayArmed),
        }
        self.emit(EngineEvent::AlertCleared {
            code: "encoder_reset",
        });
        if recording == Some(true) && self.recording.is_none() {
            self.replay_restarted();
        }
        Ok(())
    }

    pub(super) fn start_after(
        &mut self,
        error: EngineError,
        delays: &[Duration],
        mut start: impl FnMut(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let mut last = error;
        for delay in delays {
            std::thread::sleep(*delay);
            self.tries.one_more();
            match start(self) {
                Ok(()) => {
                    self.tries.is_back();
                    tracing::info!(?delay, "capture relancée après une interruption");
                    return Ok(());
                }
                Err(retry) => {
                    tracing::warn!(%retry, ?delay, "relance de la capture impossible");
                    last = retry;
                }
            }
        }
        Err(last)
    }

    fn replay_restarted(&self) {
        self.alert(
            Severity::Warning,
            Localized::new(ALERT_REPLAY_RESTARTED),
            "La capture a repris après une interruption : le replay continue, mais les secondes d'avant sont perdues.".into(),
        );
    }

    // The seconds from before such a sleep would have left the memory anyway.
    fn slept_past_the_replay(&self, error: &EngineError) -> bool {
        let replay = Hns(i64::from(self.config.replay.duration_secs) * HNS_PER_SECOND);
        matches!(error, EngineError::PcWasAsleep(pause) if *pause >= replay)
    }

    // What the user had started before the cut decides what is left running once the new file ends.
    pub(super) fn record_again(&mut self, replay_was_armed: bool) {
        self.start_recording();
        match self.recording.as_mut() {
            Some(recording) => recording.replay_was_armed = replay_was_armed,
            None if !replay_was_armed => self.disarm(),
            None => self.changed_to(EngineState::ReplayArmed),
        }
    }
}

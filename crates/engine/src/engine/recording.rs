use super::control::{Core, Recording};
use super::pipeline::Pipeline;
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::error::{EngineError, Result};
use crate::events::{EngineEvent, EngineState, Localized, Severity};
use crate::library::ensure_free_space;
use crate::record::{RecordKind, RecordTarget};

impl Core {
    pub(super) fn start_recording(&mut self) {
        self.start_recording_with(|core| core.start_capture(true));
    }

    // A capture opened for the recording alone is not said to be an armed replay.
    pub(super) fn start_recording_with(
        &mut self,
        open_capture: impl FnOnce(&mut Self) -> Result<()>,
    ) {
        if self.recording.is_some() {
            return;
        }
        let replay_was_armed = self.pipeline.is_some();
        if !replay_was_armed && let Err(error) = open_capture(self) {
            return self.arming_failed(&error);
        }
        let separate = replay_was_armed && self.config.records_separately();
        let exe_name = self.pipeline.as_ref().and_then(Pipeline::game_exe);
        let game = self.game_name(exe_name.as_deref());
        let root = self
            .config
            .storage
            .clips_root()
            .and_then(|root| ensure_free_space(&root, 0).map(|_| root));
        let include_replay = self.config.record.include_replay && replay_was_armed;
        let duration = (include_replay && !separate)
            .then(|| Hns(i64::from(self.config.replay.duration_secs) * HNS_PER_SECOND));
        let mut lost = None;
        let result = match (self.pipeline.as_mut(), root) {
            (None, _) => return,
            (Some(_), Err(error)) => Err(error),
            (Some(pipeline), Ok(root)) => {
                let target = RecordTarget {
                    root,
                    game: game.clone(),
                    split: self.config.record.split,
                    kind: RecordKind::Recording,
                };
                if separate {
                    if include_replay {
                        let saved = pipeline.save(Hns::now(), &game, &self.config, &self.events);
                        lost = saved.err();
                    }
                    pipeline.request_separate_recording(target, &self.config, &self.events)
                } else {
                    pipeline.request_recording(target, &self.config, duration, &self.events)
                }
            }
        };
        match lost {
            Some(EngineError::ClipTooShort) => {
                tracing::info!("nothing new in memory to save before the recording");
            }
            Some(error) => self.replay_not_saved(&error),
            None => {}
        }
        if let Err(error) = result {
            tracing::error!(%error, "enregistrement impossible");
            self.recording_failed(&error);
            if !replay_was_armed {
                self.disarm();
            }
            return;
        }
        self.recording = Some(Recording { replay_was_armed });
        self.changed_to(EngineState::Recording);
    }

    pub(super) fn stop_recording(&mut self) {
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.stop_recording();
        }
        self.recording_ended();
    }

    pub(super) fn recording_ended(&mut self) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        if !recording.replay_was_armed {
            self.disarm();
            return;
        }
        // Said before the restart, which can take seconds: the file is over.
        self.changed_to(EngineState::ReplayArmed);
        if self.restart_pending && !self.post_roll_running() {
            self.restart();
        }
    }

    pub(super) fn recording_failed(&self, error: &EngineError) {
        self.alert(
            Severity::Error,
            Localized::new("recording_failed").with("reason", error.localized()),
            format!("Enregistrement arrêté : {error}."),
        );
    }

    pub(super) fn post_roll_running(&self) -> bool {
        self.pipeline
            .as_ref()
            .is_some_and(Pipeline::post_roll_running)
    }

    pub(super) fn post_roll_ended(&mut self) {
        self.emit(EngineEvent::PostRoll { ends_in_secs: None });
        if self.restart_pending && self.recording.is_none() {
            self.restart();
        }
    }
}

use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};

use super::calibrating::PendingCalibration;
use super::changes::{changed_sections, needs_restart};
use super::estimate::ring_window;
use super::pipeline::Pipeline;
use super::recovery::RECOVERY_DELAYS;
use super::tracks::track_descriptors;
use super::tries::Tries;
use super::writers::Writers;
use super::{Command, LevelRate};
use crate::clock::Hns;
use crate::config::EngineConfig;
use crate::error::{EngineError, Result};
use crate::events::{EngineEvent, EngineState, Localized, Severity, tell};
use crate::paths;
use crate::perf::ProcessUsage;

pub(super) struct Core {
    pub(super) config: EngineConfig,
    pub(super) events: Sender<EngineEvent>,
    pub(super) pipeline: Option<Pipeline>,
    pub(super) level_rate: LevelRate,
    pub(super) performance: Option<ProcessUsage>,
    pub(super) commands: Sender<Command>,
    pub(super) calibration: Option<PendingCalibration>,
    pub(super) recording: Option<Recording>,
    pub(super) restart_pending: bool,
    pub(super) tries: Tries,
    pub(super) on_the_screen_card: bool,
    pub(super) keep_the_card: bool,
    pub(super) writers: Writers,
}

pub(super) struct Recording {
    pub(super) replay_was_armed: bool,
}

impl Core {
    pub(super) fn run(mut self, commands: &Receiver<Command>) {
        loop {
            let command = match self.pipeline.as_mut() {
                None if self.performance.is_some() => {
                    match commands.recv_timeout(Duration::from_millis(1_000)) {
                        Ok(command) => command,
                        Err(RecvTimeoutError::Timeout) => {
                            self.emit_idle_performance();
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => Command::Shutdown,
                    }
                }
                None => commands.recv().unwrap_or(Command::Shutdown),
                Some(pipeline) => match pipeline.pump(commands, &self.events) {
                    Ok(command) => command.unwrap_or(Command::Shutdown),
                    Err(error) => {
                        self.capture_broke(error, &RECOVERY_DELAYS, Self::start_replay);
                        continue;
                    }
                },
            };
            if self.calibration.is_some() {
                match command {
                    Command::FinishCalibration(emitted) => self.finish_calibration(emitted),
                    Command::Configure(config) => self.config = *config,
                    Command::Calibrate(reply) => {
                        reply.send(Err(EngineError::CalibrationBusy)).ok();
                    }
                    Command::Arm | Command::Disarm | Command::EndReplay => {
                        if let Some(pending) = self.calibration.as_mut() {
                            pending.was_armed = matches!(command, Command::Arm);
                        }
                    }
                    Command::SaveReplay | Command::StartRecording => self.alert(
                        Severity::Info,
                        Localized::new("calibration_running"),
                        "Calibration running: nothing is saved.".into(),
                    ),
                    Command::StopRecording
                    | Command::RecordingEnded
                    | Command::FinishClip
                    | Command::PostRollEnded => {}
                    Command::SetLevelRate(rate) => self.level_rate = rate,
                    Command::SetPerformance(enabled) => self.set_performance(enabled),
                    Command::Shutdown => break,
                }
                continue;
            }
            match command {
                Command::Arm => self.arm(),
                Command::Disarm => self.disarm_unless_recording(),
                Command::EndReplay => self.end_replay(),
                Command::SaveReplay => self.save_replay(),
                Command::StartRecording => self.start_recording(),
                Command::StopRecording => self.stop_recording(),
                Command::RecordingEnded => self.recording_ended(),
                Command::FinishClip => self.finish_clip(),
                Command::PostRollEnded => self.post_roll_ended(),
                Command::Configure(config) => self.configure(*config),
                Command::Calibrate(reply) => self.start_calibration(reply),
                Command::FinishCalibration(_) => {}
                Command::SetLevelRate(rate) => {
                    self.level_rate = rate;
                    if let Some(pipeline) = self.pipeline.as_mut() {
                        pipeline.set_level_interval(rate.interval());
                    }
                }
                Command::SetPerformance(enabled) => self.set_performance(enabled),
                Command::Shutdown => break,
            }
        }
        self.disarm();
        self.writers.finish();
    }

    pub(super) fn finish_clip(&mut self) {
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.finish_post_roll_at(Hns::now());
        }
    }

    pub(super) fn arm(&mut self) {
        if self.pipeline.is_some() {
            return;
        }
        match self.start_replay() {
            Ok(()) => self.changed_to(EngineState::ReplayArmed),
            Err(error) => self.arming_failed(&error),
        }
    }

    pub(super) fn arming_failed(&self, error: &EngineError) {
        tracing::error!(%error, "the replay could not be armed");
        self.alert(
            Severity::Error,
            Localized::new("replay_arm_failed").with("reason", error.localized()),
            format!("The replay could not be armed: {error}."),
        );
    }

    pub(super) fn restart(&mut self) {
        self.pause_capture();
        self.tries = Tries::default();
        let armed = self.try_arm();
        self.restarted(armed);
    }

    // The replay is only said to be stopped when it could not start again: a pause is not the user's stop.
    pub(super) fn restarted(&self, armed: Result<()>) {
        if let Err(error) = armed {
            self.changed_to(EngineState::Idle);
            self.arming_failed(&error);
        }
    }

    fn try_arm(&mut self) -> Result<()> {
        self.start_replay()?;
        self.changed_to(EngineState::ReplayArmed);
        Ok(())
    }

    pub(super) fn start_replay(&mut self) -> Result<()> {
        self.start_capture(false)
    }

    pub(super) fn start_capture(&mut self, recording_only: bool) -> Result<()> {
        let mut pipeline = if recording_only {
            Pipeline::start(
                &self.config.for_recording(),
                &self.events,
                self.keep_the_card,
            )?
        } else {
            Pipeline::start(&self.config, &self.events, self.keep_the_card)?
        };
        pipeline.set_level_interval(self.level_rate.interval());
        pipeline.set_performance(self.performance.is_some());
        self.on_the_screen_card = pipeline.on_the_screen_card();
        self.pipeline = Some(pipeline);
        Ok(())
    }

    fn set_performance(&mut self, enabled: bool) {
        if enabled == self.performance.is_some() {
            return;
        }
        self.performance = enabled.then(ProcessUsage::default);
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.set_performance(enabled);
        }
        if enabled && self.pipeline.is_none() {
            self.emit_idle_performance();
        }
    }

    fn emit_idle_performance(&mut self) {
        let Some(usage) = self.performance.as_mut() else {
            return;
        };
        let event = EngineEvent::PerformanceStats {
            cpu_percent: usage.cpu_percent(),
            cpu_max_percent: None,
            engine_bytes: paths::private_working_set(),
            buffer_bytes: 0,
            buffered_secs: 0.0,
            capture: None,
        };
        self.emit(event);
    }

    // Decided here: a recording asked just before may not have said yet that it runs.
    pub(super) fn end_replay(&mut self) {
        if self.recording.is_some() || self.cuts_a_clip() {
            tracing::info!("the replay stays armed: a video is being written");
        } else {
            self.disarm();
        }
    }

    // The app refuses it too, but from a state that may be a moment late.
    fn disarm_unless_recording(&mut self) {
        if self.recording.is_none() {
            return self.disarm();
        }
        let refused = EngineError::DisarmWhileRecording;
        self.alert(
            Severity::Warning,
            Localized::new("replay_not_disarmed").with("reason", refused.localized()),
            format!("The replay stays armed: {refused}."),
        );
    }

    pub(super) fn disarm(&mut self) {
        self.tries = Tries::default();
        if self.stop_capture() {
            self.changed_to(EngineState::Idle);
        }
    }

    // Without "idle", nothing else says that the memory and the levels are gone.
    pub(super) fn pause_capture(&mut self) {
        if self.stop_capture() {
            self.emit(EngineEvent::AudioLevels { levels: Vec::new() });
            self.emit(EngineEvent::ReplayStats {
                buffered_secs: 0.0,
                bytes: 0,
            });
        }
    }

    // False when nothing was running.
    fn stop_capture(&mut self) -> bool {
        self.recording = None;
        self.restart_pending = false;
        let Some(mut pipeline) = self.pipeline.take() else {
            return false;
        };
        self.writers.take_from(&mut pipeline.writers);
        let post_roll = pipeline.post_roll_running();
        pipeline.stop();
        if post_roll {
            self.emit(EngineEvent::PostRoll { ends_in_secs: None });
        }
        true
    }

    pub(super) fn configure(&mut self, config: EngineConfig) {
        let recorded_otherwise = self.config.record.video != config.record.video;
        let restart = self.pipeline.as_ref().is_some_and(|pipeline| {
            needs_restart(&self.config, &config)
                || (recorded_otherwise && !pipeline.can_record(&config))
        });
        let renamed = track_descriptors(&self.config) != track_descriptors(&config);
        let changed = changed_sections(&self.config, &config);
        if let Some(pipeline) = self.pipeline.as_mut() {
            pipeline.set_window(ring_window(&config));
        }
        self.config = config;
        let deferred = restart && (self.recording.is_some() || self.post_roll_running());
        tracing::info!(?changed, restart, deferred, "settings received");
        if deferred {
            tracing::info!("sources changed during a recording: restart when it ends");
            self.restart_pending = true;
            return;
        }
        if renamed && !restart && self.pipeline.is_some() {
            self.emit(EngineEvent::TracksRenamed {
                tracks: track_descriptors(&self.config),
            });
        }
        if restart {
            tracing::info!("sources or capture area changed: replay restart");
            self.restart();
        }
    }

    pub(super) fn alert(&self, severity: Severity, text: Localized, message: String) {
        self.emit(EngineEvent::Alert {
            severity,
            text,
            message,
        });
    }

    pub(super) fn changed_to(&self, state: EngineState) {
        self.emit(EngineEvent::StateChanged { state });
    }

    pub(super) fn emit(&self, event: EngineEvent) {
        tell(&self.events, event);
    }
}

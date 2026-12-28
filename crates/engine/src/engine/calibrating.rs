use std::time::Duration;

use crossbeam_channel::Sender;

use super::Command;
use super::control::Core;
use super::pipeline::Pipeline;
use super::recovery::RECOVERY_DELAYS;
use super::tracks::track_descriptors;
use crate::calibrate::{
    Calibration, EMIT_SECONDS, TrackMeasurement, calibration_config, emit_flashes, measure_tracks,
    proposals, read_signals,
};
use crate::clock::Hns;
use crate::config::EngineConfig;
use crate::error::{EngineError, Result};
use crate::events::EngineState;
use crate::paths;

const CALIBRATION_WARMUP: Duration = Duration::from_millis(800);

pub(super) struct PendingCalibration {
    pub(super) reply: Sender<Result<Calibration>>,
    pub(super) config: EngineConfig,
    pub(super) was_armed: bool,
    pub(super) cut: Option<EngineError>,
}

impl Core {
    pub(super) fn start_calibration(&mut self, reply: Sender<Result<Calibration>>) {
        if self.recording.is_some() {
            reply.send(Err(EngineError::RecordingRunning)).ok();
            return;
        }
        let own_exe = std::env::current_exe()
            .ok()
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "palaclips-app.exe".into());
        let config = calibration_config(&self.config, &own_exe);
        let was_armed = self.pipeline.is_some();
        self.disarm();
        match Pipeline::start(&config, &self.events, false) {
            Ok(pipeline) => self.pipeline = Some(pipeline),
            Err(error) => {
                if was_armed {
                    self.arm();
                }
                reply.send(Err(error)).ok();
                return;
            }
        }
        let commands = self.commands.clone();
        let device = config.audio.output_device_id.clone();
        let spawned = std::thread::Builder::new()
            .name("palaclips-calibration".into())
            .spawn(move || {
                std::thread::sleep(CALIBRATION_WARMUP);
                let emitted = emit_flashes(EMIT_SECONDS, device.as_deref());
                std::thread::sleep(CALIBRATION_WARMUP);
                commands.send(Command::FinishCalibration(emitted)).ok();
            });
        if let Err(error) = spawned {
            self.disarm();
            if was_armed {
                self.arm();
            }
            reply.send(Err(error.into())).ok();
            return;
        }
        self.calibration = Some(PendingCalibration {
            reply,
            config,
            was_armed,
            cut: None,
        });
    }

    pub(super) fn finish_calibration(&mut self, emitted: Result<()>) {
        self.end_calibration(emitted, &RECOVERY_DELAYS, Self::start_replay);
    }

    pub(super) fn end_calibration(
        &mut self,
        emitted: Result<()>,
        delays: &[Duration],
        mut start: impl FnMut(&mut Self) -> Result<()>,
    ) {
        let Some(pending) = self.calibration.take() else {
            return;
        };
        let cut = pending.cut.is_some();
        let result = match pending.cut {
            Some(error) => Err(error),
            None => emitted.and_then(|()| self.measure_calibration(&pending.config)),
        };
        if let Some(pipeline) = self.pipeline.take() {
            pipeline.stop();
        }
        if let Ok(calibration) = &result {
            tracing::info!(?calibration, "calibration ended");
        }
        // Arming again may take several tries: the answer does not wait for them.
        pending.reply.send(result).ok();
        // The calibration announced its own capture: "idle" says that it is gone.
        self.changed_to(EngineState::Idle);
        if !pending.was_armed {
            return;
        }
        let armed = if cut {
            self.start_after(EngineError::CalibrationStopped, delays, start)
        } else {
            start(self)
        };
        match armed {
            Ok(()) => self.changed_to(EngineState::ReplayArmed),
            Err(error) => self.arming_failed(&error),
        }
    }

    fn measure_calibration(&mut self, config: &EngineConfig) -> Result<Calibration> {
        let pipeline = self
            .pipeline
            .as_mut()
            .ok_or(EngineError::CalibrationStopped)?;
        let path = paths::calibration_clip_path()?;
        let job = pipeline.clip_job(Hns::now(), path.clone(), config)?;
        let signals = job.write().and_then(|_| read_signals(&path));
        std::fs::remove_file(&path).ok();
        let tracks = track_descriptors(config)
            .into_iter()
            .zip(measure_tracks(&signals?))
            .map(|(track, measurement)| TrackMeasurement {
                kind: track.kind,
                title: track.title,
                measurement,
            })
            .collect();
        Ok(proposals(&self.config.audio, tracks))
    }
}

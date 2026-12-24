use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};

use crate::audio::SAMPLE_RATE;
use crate::calibrate::Calibration;
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::config::EngineConfig;
use crate::error::{EngineError, Result};
use crate::events::EngineEvent;
use crate::record::{Journal, recover_interrupted};

mod calibrating;
mod changes;
mod control;
mod estimate;
mod pipeline;
mod recording;
mod recovery;
mod saving;
mod tracks;
mod tries;
mod writers;

pub use changes::needs_restart;
use control::Core;
pub use estimate::{ReplayEstimate, estimate_replay, estimate_replay_of, try_video_output};
pub use tracks::{audio_sources, mixdowns, track_descriptors};
use tries::Tries;
use writers::Writers;

const COMMAND_QUEUE: usize = 16;
const EVENT_QUEUE: usize = 256;
const LEVELS_FOCUSED: Hns = Hns::from_millis(50);
const LEVELS_BACKGROUND: Hns = Hns::from_millis(500);
pub(crate) const AAC_PACKET: Hns = Hns(1_024 * HNS_PER_SECOND / SAMPLE_RATE as i64);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LevelRate {
    #[default]
    Off,
    Focused,
    Background,
}

impl LevelRate {
    fn interval(self) -> Option<Hns> {
        match self {
            Self::Off => None,
            Self::Focused => Some(LEVELS_FOCUSED),
            Self::Background => Some(LEVELS_BACKGROUND),
        }
    }
}

const CALIBRATION_TIMEOUT: Duration = Duration::from_secs(90);

enum Command {
    Arm,
    Disarm,
    EndReplay,
    SaveReplay,
    StartRecording,
    StopRecording,
    RecordingEnded,
    FinishClip,
    PostRollEnded,
    Configure(Box<EngineConfig>),
    SetLevelRate(LevelRate),
    SetPerformance(bool),
    Calibrate(Sender<Result<Calibration>>),
    FinishCalibration(Result<()>),
    Shutdown,
}

pub struct Engine {
    commands: Sender<Command>,
    events: Receiver<EngineEvent>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct EngineHandle {
    commands: Sender<Command>,
}

impl std::fmt::Debug for EngineHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHandle").finish_non_exhaustive()
    }
}

impl Engine {
    pub fn start(config: EngineConfig) -> Result<Self> {
        Self::start_with_journal(config, Journal::open_default().ok())
    }

    pub fn start_with_journal(config: EngineConfig, journal: Option<Journal>) -> Result<Self> {
        config.validate()?;
        let (commands, command_rx) = bounded(COMMAND_QUEUE);
        let (event_tx, events) = bounded(EVENT_QUEUE);
        let own_commands = commands.clone();
        if let Some(journal) = journal
            && !journal.entries().is_ok_and(|entries| entries.is_empty())
        {
            let recovered = event_tx.clone();
            std::thread::Builder::new()
                .name("palaclips-recover".into())
                .spawn(move || recover_interrupted(&journal, &recovered))?;
        }
        let thread = std::thread::Builder::new()
            .name("palaclips-engine".into())
            .spawn(move || {
                Core {
                    config,
                    events: event_tx,
                    pipeline: None,
                    level_rate: LevelRate::Off,
                    performance: None,
                    commands: own_commands,
                    calibration: None,
                    recording: None,
                    restart_pending: false,
                    tries: Tries::default(),
                    writers: Writers::default(),
                }
                .run(&command_rx)
            })?;
        Ok(Self {
            commands,
            events,
            thread: Some(thread),
        })
    }

    pub fn handle(&self) -> EngineHandle {
        EngineHandle {
            commands: self.commands.clone(),
        }
    }

    pub fn events(&self) -> &Receiver<EngineEvent> {
        &self.events
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.commands.send(Command::Shutdown).ok();
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

impl EngineHandle {
    pub fn arm(&self) -> Result<()> {
        self.send(Command::Arm)
    }

    pub fn disarm(&self) -> Result<()> {
        self.send(Command::Disarm)
    }

    // Does nothing while a video is being written.
    pub fn end_replay(&self) -> Result<()> {
        self.send(Command::EndReplay)
    }

    pub fn save_replay(&self) -> Result<()> {
        self.send(Command::SaveReplay)
    }

    pub fn start_recording(&self) -> Result<()> {
        self.send(Command::StartRecording)
    }

    pub fn stop_recording(&self) -> Result<()> {
        self.send(Command::StopRecording)
    }

    pub fn finish_clip(&self) -> Result<()> {
        self.send(Command::FinishClip)
    }

    pub fn set_level_rate(&self, rate: LevelRate) -> Result<()> {
        self.send(Command::SetLevelRate(rate))
    }

    pub fn set_performance(&self, enabled: bool) -> Result<()> {
        self.send(Command::SetPerformance(enabled))
    }

    pub fn configure(&self, config: EngineConfig) -> Result<()> {
        config.validate()?;
        self.send(Command::Configure(Box::new(config)))
    }

    pub fn calibrate(&self) -> Result<Calibration> {
        let (reply, result) = bounded(1);
        self.send(Command::Calibrate(reply))?;
        result
            .recv_timeout(CALIBRATION_TIMEOUT)
            .map_err(|_| EngineError::Stopped)?
    }

    fn send(&self, command: Command) -> Result<()> {
        self.commands
            .send(command)
            .map_err(|_| EngineError::Stopped)
    }
}

#[cfg(test)]
mod tests;

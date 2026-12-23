use palaclips_app_core::view::status::recording_config;
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::{ReplayEstimate, estimate_replay};
use palaclips_engine::events::EngineEvent;

pub type Measured = (Option<ReplayEstimate>, Option<ReplayEstimate>);

// What a configuration gives, asked once for each.
#[derive(Default)]
pub struct Estimates {
    asked_for: Option<EngineConfig>,
    pub replay: Option<ReplayEstimate>,
    // None while the recordings are made as the replay is.
    pub recording: Option<ReplayEstimate>,
}

impl Estimates {
    // Whether it still has to be measured.
    pub fn ask(&mut self, config: &EngineConfig) -> bool {
        if self.asked_for.as_ref() == Some(config) {
            return false;
        }
        self.asked_for = Some(config.clone());
        true
    }

    pub fn answered(&mut self, (replay, recording): Measured) {
        self.replay = replay;
        self.recording = recording;
    }

    pub fn forget(&mut self) {
        self.asked_for = None;
    }

    pub fn of_the_recordings(&self) -> Option<&ReplayEstimate> {
        self.recording.as_ref().or(self.replay.as_ref())
    }
}

// The size of the image comes from it.
pub fn changes_the_source(event: &EngineEvent) -> bool {
    matches!(
        event,
        EngineEvent::CaptureStarted { .. } | EngineEvent::SourceChanged { .. }
    )
}

pub fn measure(config: &EngineConfig) -> Measured {
    let recording = recording_config(config);
    (read(config), recording.as_ref().and_then(read))
}

fn read(config: &EngineConfig) -> Option<ReplayEstimate> {
    estimate_replay(config)
        .inspect_err(|error| tracing::warn!(%error, "qualité de la capture non estimée"))
        .ok()
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::{SCREEN, capture_started};
    use palaclips_engine::events::EngineState;

    use super::*;

    #[test]
    fn a_configuration_is_measured_once_until_it_is_forgotten() {
        let mut estimates = Estimates::default();
        let mut config = EngineConfig::default();
        assert!(estimates.ask(&config));
        assert!(!estimates.ask(&config));
        config.video.fps += 1;
        assert!(estimates.ask(&config));
        estimates.forget();
        assert!(estimates.ask(&config));
    }

    #[test]
    fn a_capture_that_starts_or_moves_changes_the_source() {
        let armed = EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        };
        let moved = EngineEvent::SourceChanged {
            source_mode: SCREEN,
        };
        assert!(changes_the_source(&capture_started(&[])));
        assert!(changes_the_source(&moved));
        assert!(!changes_the_source(&armed));
    }
}

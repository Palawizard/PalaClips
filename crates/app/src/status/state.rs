use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::Dismissed;
use palaclips_app_core::view::library::{PendingRefresh, brings_a_clip};
use palaclips_app_core::view::performance::Measures;
use palaclips_app_core::view::status::PendingActions;
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::ReplayEstimate;
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::library::ClipSummary;

use crate::pictures::Thumbnail;

#[derive(Default)]
pub struct Estimates {
    pub asked_for: Option<EngineConfig>,
    pub replay: Option<ReplayEstimate>,
    pub recording: Option<ReplayEstimate>,
}

#[derive(Default)]
pub struct State {
    pub pending: PendingActions,
    pub dismissed: Dismissed,
    pub measures: Option<Measures>,
    pub clips: Option<Vec<ClipSummary>>,
    pub clips_error: Option<Localized>,
    pub fresh: Option<String>,
    pub saved: i32,
    pub storage: Option<StorageStatus>,
    pub estimates: Estimates,
    pub library: PendingRefresh,
    pub performance_open: bool,
    pub action_error: Option<Localized>,
    pub notice: Option<Localized>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reaction {
    pub page: bool,
    pub clips: bool,
}

impl State {
    pub fn receive(&mut self, event: &EngineEvent) -> Reaction {
        self.pending.apply(event);
        match event {
            EngineEvent::PerformanceStats { .. } => self.measures = Measures::read(event),
            EngineEvent::ClipSaved { path, .. } => {
                self.fresh = Some(path.clone());
                self.saved += 1;
            }
            EngineEvent::CaptureStarted { .. } | EngineEvent::SourceChanged { .. } => {
                self.estimates.asked_for = None;
            }
            _ => {}
        }
        Reaction {
            page: !matches!(event, EngineEvent::AudioLevels { .. }),
            clips: brings_a_clip(event),
        }
    }

    pub fn clips_read(&mut self, clips: Result<Vec<ClipSummary>, Localized>) {
        match clips {
            Ok(clips) => (self.clips, self.clips_error) = (Some(clips), None),
            Err(error) => self.clips_error = Some(error),
        }
    }

    pub fn thumbnails(&self) -> Vec<Thumbnail> {
        self.clips.iter().flatten().map(Thumbnail::from).collect()
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::{SCREEN, capture_started};
    use palaclips_engine::events::{EngineState, SaveOrigin};

    use super::*;

    #[test]
    fn a_saved_clip_is_new_counted_and_asks_for_the_clips() {
        let mut state = State::default();
        for (saved, path) in [(1, "a.mp4"), (2, "b.mp4")] {
            let event = EngineEvent::ClipSaved {
                path: path.into(),
                duration_secs: 30.0,
                save_latency_ms: 10,
                thumbnail: None,
                origin: SaveOrigin::Replay,
            };
            let reaction = state.receive(&event);
            assert!(reaction.clips && reaction.page);
            assert_eq!((state.fresh.as_deref(), state.saved), (Some(path), saved));
        }
    }

    #[test]
    fn another_source_has_its_quality_estimated_again() {
        let started = capture_started(&[]);
        let armed = EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        };
        let changed = EngineEvent::SourceChanged {
            source_mode: SCREEN,
        };
        for (event, kept) in [(started, false), (changed, false), (armed, true)] {
            let mut state = State::default();
            state.estimates.asked_for = Some(EngineConfig::default());
            let reaction = state.receive(&event);
            assert_eq!(state.estimates.asked_for.is_some(), kept, "{event:?}");
            assert!(!reaction.clips);
        }
    }

    #[test]
    fn an_unreachable_folder_keeps_the_clips_already_shown() {
        let mut state = State::default();
        let clip = ClipSummary {
            path: "a.mp4".into(),
            game: String::new(),
            modified_ms: 1,
            size_bytes: 1,
            duration_secs: 1.0,
            tracks: Vec::new(),
            thumbnail: None,
        };
        state.clips_read(Ok(vec![clip]));
        let error = Localized::new("clips_folder_unreachable");
        state.clips_read(Err(error.clone()));
        assert_eq!(state.clips_error, Some(error));
        assert_eq!(state.thumbnails().len(), 1);
        state.clips_read(Ok(Vec::new()));
        assert_eq!(state.clips_error, None);
        assert!(state.thumbnails().is_empty());
    }
}

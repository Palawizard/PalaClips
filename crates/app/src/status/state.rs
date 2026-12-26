use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::Dismissed;
use palaclips_app_core::view::last_list::LastList;
use palaclips_app_core::view::library::{PendingRefresh, brings_a_clip};
use palaclips_app_core::view::menu::CardAction;
use palaclips_app_core::view::performance::Measures;
use palaclips_app_core::view::status::PendingActions;
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::library::ClipSummary;

use crate::estimates::{Estimates, changes_the_source};
use crate::pictures::Thumbnail;

#[derive(Default)]
pub struct State {
    pub pending: PendingActions,
    pub dismissed: Dismissed,
    pub measures: Option<Measures>,
    pub clips: LastList<ClipSummary>,
    pub fresh: Option<String>,
    pub saved: i32,
    pub storage: Option<StorageStatus>,
    pub estimates: Estimates,
    pub library: PendingRefresh,
    pub performance_open: bool,
    pub action_error: Option<Localized>,
    pub notice: Option<Localized>,
    pub menu: Option<(String, Vec<CardAction>)>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reaction {
    pub page: bool,
    pub clips: bool,
}

impl State {
    pub fn receive(&mut self, event: &EngineEvent) -> Reaction {
        self.pending.apply(event);
        if changes_the_source(event) {
            self.estimates.forget();
        }
        match event {
            EngineEvent::PerformanceStats { .. } => self.measures = Measures::read(event),
            EngineEvent::ClipSaved { path, .. } => {
                self.fresh = Some(path.clone());
                self.saved += 1;
            }
            _ => {}
        }
        Reaction {
            page: !matches!(event, EngineEvent::AudioLevels { .. }),
            clips: brings_a_clip(event),
        }
    }

    pub fn thumbnails(&self) -> Vec<Thumbnail> {
        self.clips.items().iter().map(Thumbnail::from).collect()
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::SaveOrigin;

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
        state.clips.answered(Ok(vec![clip]));
        let error = Localized::new("clips_folder_unreachable");
        state.clips.answered(Err(error));
        assert_eq!(state.thumbnails().len(), 1);
        state.clips.answered(Ok(Vec::new()));
        assert!(state.thumbnails().is_empty());
    }
}

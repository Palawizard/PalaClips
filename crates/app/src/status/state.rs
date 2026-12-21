use std::time::Instant;

use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::Dismissed;
use palaclips_app_core::view::levels::Meters;
use palaclips_app_core::view::library::{PendingRefresh, brings_a_clip};
use palaclips_app_core::view::performance::Measures;
use palaclips_app_core::view::status::PendingActions;
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::ReplayEstimate;
use palaclips_engine::events::{EngineEvent, EngineState, Localized};
use palaclips_engine::library::ClipSummary;
use slint::Image;

use super::scene::Picture;
use crate::icons::Pixels;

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
    pub meters: Meters,
    pub in_background: bool,
    pub spoken_at: Option<Instant>,
    pub measures: Option<Measures>,
    pub clips: Option<Vec<Picture>>,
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
    pub meters: bool,
    pub clips: bool,
}

#[derive(Debug)]
pub enum Thumbnail {
    Shown,
    Read(Option<Pixels>),
}

pub type ReadClips = Result<Vec<(ClipSummary, Thumbnail)>, Localized>;

impl State {
    pub fn receive(&mut self, event: &EngineEvent, now: Instant) -> Reaction {
        self.pending.apply(event);
        let mut reaction = Reaction {
            page: true,
            clips: brings_a_clip(event),
            ..Default::default()
        };
        match event {
            EngineEvent::AudioLevels { levels } => {
                self.meters.push(levels, now);
                reaction.page = false;
                reaction.meters = true;
            }
            EngineEvent::PerformanceStats { .. } => self.measures = Measures::read(event),
            EngineEvent::ClipSaved { path, .. } => {
                self.fresh = Some(path.clone());
                self.saved += 1;
            }
            EngineEvent::StateChanged {
                state: EngineState::Idle,
            } => {
                self.meters.clear();
                reaction.meters = true;
            }
            EngineEvent::CaptureStarted { .. } | EngineEvent::SourceChanged { .. } => {
                self.estimates.asked_for = None;
            }
            _ => {}
        }
        reaction
    }

    pub fn shown_thumbnails(&self) -> Vec<(String, u64)> {
        self.clips
            .iter()
            .flatten()
            .filter(|picture| picture.image.size().width > 0)
            .map(|Picture { clip, .. }| (clip.path.clone(), clip.modified_ms))
            .collect()
    }

    // False when a thumbnail believed to be shown went away in the meantime: it has to be read.
    #[must_use]
    pub fn clips_read(&mut self, clips: ReadClips) -> bool {
        let clips = match clips {
            Ok(clips) => clips,
            Err(error) => {
                self.clips_error = Some(error);
                return true;
            }
        };
        self.clips_error = None;
        let mut shown = self.clips.take().unwrap_or_default();
        let mut complete = true;
        let mut still_shown = |clip: &ClipSummary| {
            let kept = shown
                .iter_mut()
                .find(|picture| same_file(&picture.clip, clip))
                .map(|picture| std::mem::take(&mut picture.image));
            complete &= kept.is_some();
            kept.unwrap_or_default()
        };
        let pictures = clips.into_iter().map(|(clip, thumbnail)| {
            let image = match thumbnail {
                Thumbnail::Shown => still_shown(&clip),
                Thumbnail::Read(pixels) => pixels.map(Image::from_rgba8).unwrap_or_default(),
            };
            Picture { clip, image }
        });
        self.clips = Some(pictures.collect());
        complete
    }
}

fn same_file(a: &ClipSummary, b: &ClipSummary) -> bool {
    a.path == b.path && a.modified_ms == b.modified_ms
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::{SaveOrigin, SourceMode};

    use super::*;

    fn clip(path: &str, modified_ms: u64) -> ClipSummary {
        ClipSummary {
            path: path.into(),
            game: String::new(),
            modified_ms,
            size_bytes: 1,
            duration_secs: 1.0,
            tracks: Vec::new(),
            thumbnail: None,
        }
    }

    fn read(width: u32) -> Thumbnail {
        Thumbnail::Read(Some(Pixels::new(width, 1)))
    }

    fn widths(state: &State) -> Vec<(String, u32)> {
        let clips = state.clips.iter().flatten();
        clips
            .map(|picture| (picture.clip.path.clone(), picture.image.size().width))
            .collect()
    }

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
            let reaction = state.receive(&event, Instant::now());
            assert!(reaction.clips && reaction.page && !reaction.meters);
            assert_eq!((state.fresh.as_deref(), state.saved), (Some(path), saved));
        }
    }

    #[test]
    fn another_source_has_its_quality_estimated_again() {
        let source_mode = SourceMode {
            width: 2560,
            height: 1440,
            refresh_hz: Some(240),
        };
        let started = EngineEvent::CaptureStarted {
            source: Localized::new("source_primary_screen"),
            width: 2560,
            height: 1440,
            fps: 60,
            source_mode,
            tracks: Vec::new(),
        };
        let armed = EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        };
        let changed = EngineEvent::SourceChanged { source_mode };
        for (event, kept) in [(started, false), (changed, false), (armed, true)] {
            let mut state = State::default();
            state.estimates.asked_for = Some(EngineConfig::default());
            let reaction = state.receive(&event, Instant::now());
            assert_eq!(state.estimates.asked_for.is_some(), kept, "{event:?}");
            assert!(!reaction.clips);
        }
    }

    #[test]
    fn a_known_clip_keeps_its_picture() {
        let mut state = State::default();
        let first = vec![(clip("a", 1), read(10)), (clip("b", 1), read(20))];
        assert!(state.clips_read(Ok(first)));
        assert_eq!(state.shown_thumbnails().len(), 2);
        let next = vec![
            (clip("new", 1), read(30)),
            (clip("a", 1), Thumbnail::Shown),
            (clip("b", 2), read(40)),
        ];
        assert!(state.clips_read(Ok(next)));
        let expected = [("new", 30), ("a", 10), ("b", 40)];
        assert_eq!(widths(&state), expected.map(|(path, w)| (path.into(), w)));
    }

    #[test]
    fn a_picture_lost_between_two_readings_is_asked_again() {
        let mut state = State::default();
        assert!(state.clips_read(Ok(vec![(clip("a", 1), read(10))])));
        assert!(state.clips_read(Ok(Vec::new())));
        assert!(!state.clips_read(Ok(vec![(clip("a", 1), Thumbnail::Shown)])));
        assert_eq!(state.shown_thumbnails(), []);
        assert!(state.clips_read(Ok(vec![(clip("a", 1), Thumbnail::Read(None))])));
    }

    #[test]
    fn an_unreachable_folder_keeps_the_clips_already_shown() {
        let mut state = State::default();
        assert!(state.clips_read(Ok(vec![(clip("a", 1), read(10))])));
        let error = Localized::new("clips_folder_unreachable");
        assert!(state.clips_read(Err(error.clone())));
        assert_eq!(state.clips_error, Some(error));
        assert_eq!(widths(&state), [("a".to_owned(), 10)]);
        assert!(state.clips_read(Ok(Vec::new())));
        assert_eq!(state.clips_error, None);
    }
}

use std::time::{Duration, Instant};

use palaclips_engine::events::EngineEvent;

use crate::library::LibraryChange;

const REFRESH_DELAY: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
pub struct PendingRefresh {
    removed: Vec<String>,
    due_at: Option<Instant>,
}

impl PendingRefresh {
    pub fn due_at(&self) -> Option<Instant> {
        self.due_at
    }

    pub fn push(&mut self, change: LibraryChange, now: Instant) -> Duration {
        self.removed.extend(change.removed);
        self.due_at = Some(now + REFRESH_DELAY);
        REFRESH_DELAY
    }

    pub fn take(&mut self, now: Instant) -> Option<LibraryChange> {
        self.due_at.take_if(|due_at| now >= *due_at)?;
        Some(LibraryChange {
            removed: std::mem::take(&mut self.removed),
        })
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }
}

pub fn brings_a_clip(event: &EngineEvent) -> bool {
    match event {
        EngineEvent::ClipSaved { .. } => true,
        EngineEvent::Alert { text, .. } => text.code == "recording_recovered",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::{EngineState, Localized, SaveOrigin, Severity};

    use super::*;
    use crate::status::alert;

    #[test]
    fn a_saved_clip_or_a_recovered_recording_is_a_new_clip() {
        for (code, brings) in [("recording_recovered", true), ("recording_failed", false)] {
            let event = alert(Severity::Info, Localized::new(code));
            assert_eq!(brings_a_clip(&event), brings, "{code}");
        }
        assert!(brings_a_clip(&EngineEvent::ClipSaved {
            path: "clip.mp4".into(),
            duration_secs: 30.0,
            save_latency_ms: 10,
            thumbnail: None,
            origin: SaveOrigin::Replay,
        }));
        let idle = EngineState::Idle;
        assert!(!brings_a_clip(&EngineEvent::StateChanged { state: idle }));
    }

    fn removed(paths: &[&str]) -> LibraryChange {
        LibraryChange {
            removed: paths.iter().map(|path| (*path).to_owned()).collect(),
        }
    }

    fn taken(pending: &mut PendingRefresh, now: Instant) -> Option<Vec<String>> {
        pending.take(now).map(|change| change.removed)
    }

    #[test]
    fn a_deleted_clip_refreshes_the_list_without_reopening_the_page() {
        let start = Instant::now();
        let mut pending = PendingRefresh::default();
        pending.push(removed(&[r"C:\Clips\a.mp4"]), start);
        assert_eq!(
            taken(&mut pending, start + REFRESH_DELAY),
            Some(vec![r"C:\Clips\a.mp4".into()])
        );
    }

    #[test]
    fn changes_close_together_refresh_once_with_every_removed_clip() {
        let start = Instant::now();
        let last = start + Duration::from_millis(150);
        let mut pending = PendingRefresh::default();
        pending.push(removed(&["a.mp4"]), start);
        pending.push(removed(&[]), last);
        pending.push(removed(&["b.mp4"]), last);
        let due = last + REFRESH_DELAY;
        assert_eq!(pending.due_at(), Some(due));
        assert_eq!(taken(&mut pending, due - Duration::from_millis(1)), None);
        assert_eq!(
            taken(&mut pending, due),
            Some(vec!["a.mp4".into(), "b.mp4".into()])
        );
        assert_eq!(taken(&mut pending, due), None);
        pending.push(removed(&[]), due);
        assert_eq!(taken(&mut pending, due + REFRESH_DELAY), Some(Vec::new()));
    }

    #[test]
    fn leaving_the_page_drops_the_pending_refresh() {
        let start = Instant::now();
        let mut pending = PendingRefresh::default();
        pending.push(removed(&["a.mp4"]), start);
        pending.cancel();
        assert_eq!(pending.due_at(), None);
        assert_eq!(taken(&mut pending, start + REFRESH_DELAY), None);
    }
}

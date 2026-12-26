use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;

use crate::i18n::{Language, phrase};
use crate::joining::{JoinFinished, JoinProgress};
use crate::view::alerts::message;
use crate::view::format::{clock, percent, read_together};
use crate::view::gallery::{Calendar, clip_title, counted};

// The clips to put end to end, in the box above the gallery.
#[derive(Debug)]
pub struct Joining {
    pub id: u32,
    clips: Vec<Clip>,
    // Said before anything starts: these clips cannot go together.
    refused: Option<Localized>,
    failed: Option<Localized>,
    progress: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinLine {
    pub title: String,
    pub detail: String,
    pub label: String,
    pub up: String,
    pub down: String,
    pub can_rise: bool,
    pub can_sink: bool,
}

impl Joining {
    // From the oldest to the newest: the order things happened in.
    pub fn new(id: u32, mut clips: Vec<Clip>) -> Self {
        clips.sort_by_key(|clip| clip.modified_ms);
        Self {
            id,
            clips,
            refused: None,
            failed: None,
            progress: None,
        }
    }

    pub fn paths(&self) -> Vec<String> {
        self.clips.iter().map(|clip| clip.path.clone()).collect()
    }

    pub fn is_running(&self) -> bool {
        self.progress.is_some()
    }

    pub fn can_start(&self) -> bool {
        self.refused.is_none() && !self.is_running()
    }

    fn place(&self, index: usize, up: bool) -> Option<usize> {
        let to = if up { index.checked_sub(1)? } else { index + 1 };
        (!self.is_running() && index.max(to) < self.clips.len()).then_some(to)
    }

    // Gives the new place of the clip.
    pub fn shift(&mut self, index: usize, up: bool) -> Option<usize> {
        let to = self.place(index, up)?;
        self.clips.swap(index, to);
        self.failed = None;
        Some(to)
    }

    pub fn checked(&mut self, answer: Result<(), Localized>) {
        self.refused = answer.err();
    }

    pub fn start(&mut self) {
        self.failed = None;
        self.progress = Some(0.0);
    }

    pub fn moved(&mut self, moved: &JoinProgress) {
        if moved.id == self.id && self.is_running() {
            self.progress = Some(moved.progress);
        }
    }

    // True when the new clip is there: the box has nothing left to say.
    pub fn ended(&mut self, finished: &JoinFinished) -> bool {
        self.progress = None;
        self.failed = finished.failure().cloned();
        finished.path.is_some()
    }

    pub fn progress(&self) -> f64 {
        self.progress.unwrap_or_default()
    }

    pub fn percent(&self, language: Language) -> String {
        percent(language, self.progress() * 100.0, 0)
    }

    pub fn title(&self, language: Language) -> String {
        counted(language, "join.title", self.clips.len())
    }

    pub fn total(&self, language: Language) -> String {
        let seconds: f64 = self.clips.iter().map(|clip| clip.duration_secs).sum();
        phrase(
            language,
            "join.total",
            &[("duration", clock(seconds).into())],
        )
    }

    pub fn trouble(&self, language: Language) -> String {
        let trouble = self.refused.as_ref().or(self.failed.as_ref());
        trouble
            .map(|error| message(language, error))
            .unwrap_or_default()
    }

    pub fn lines(&self, calendar: &Calendar) -> Vec<JoinLine> {
        let language = calendar.language;
        let lines = self.clips.iter().enumerate().map(|(index, clip)| {
            let title = clip_title(clip);
            let named = |key| phrase(language, key, &[("name", title.into())]);
            let detail = format!(
                "{} · {}",
                calendar.day_and_time(clip.modified_ms),
                clock(clip.duration_secs)
            );
            JoinLine {
                label: read_together(language, &[title, &detail]),
                detail,
                up: named("join.up"),
                down: named("join.down"),
                can_rise: self.place(index, true).is_some(),
                can_sink: self.place(index, false).is_some(),
                title: title.to_owned(),
            }
        });
        lines.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::CANCELLED;
    use crate::testing::listed_clip;

    const FR: Language = Language::Fr;

    fn joining() -> Joining {
        let clips = [("c", 3_000), ("a", 1_000), ("b", 2_000)];
        Joining::new(5, clips.map(|(name, ms)| listed_clip(name, ms)).to_vec())
    }

    fn names(joining: &Joining) -> Vec<&str> {
        let clips = joining.clips.iter();
        clips.map(|clip| clip.name.as_str()).collect()
    }

    fn ended(error: Option<&'static str>) -> JoinFinished {
        JoinFinished {
            id: 5,
            sources: Vec::new(),
            path: error.is_none().then(|| "a_assemblage.mp4".into()),
            error: error.map(Localized::new),
        }
    }

    #[test]
    fn clips_go_from_the_oldest_to_the_newest_until_they_are_moved() {
        let mut joining = joining();
        assert_eq!(names(&joining), ["a", "b", "c"]);
        assert_eq!(joining.shift(2, true), Some(1));
        assert_eq!(names(&joining), ["a", "c", "b"]);
        assert_eq!(joining.shift(0, false), Some(1));
        assert_eq!(names(&joining), ["c", "a", "b"]);
        for (index, up) in [(0, true), (2, false), (3, true), (9, false)] {
            assert_eq!(joining.shift(index, up), None, "{index}");
        }
        assert_eq!(names(&joining), ["c", "a", "b"]);
    }

    #[test]
    fn a_clip_can_only_be_moved_inside_the_list_and_before_the_start() {
        let mut joining = joining();
        let moves = |joining: &Joining| {
            let lines = joining.lines(&Calendar::now(FR)).into_iter();
            lines
                .map(|line| (line.can_rise, line.can_sink))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            moves(&joining),
            [(false, true), (true, true), (true, false)]
        );
        joining.start();
        assert_eq!(moves(&joining), [(false, false); 3]);
    }

    #[test]
    fn clips_that_do_not_go_together_cannot_be_started() {
        let mut joining = joining();
        assert!(joining.can_start());
        joining.checked(Err(Localized::new("join_codec_differs")));
        assert!(!joining.can_start());
        assert_ne!(joining.trouble(FR), "");
        joining.shift(0, false);
        assert_ne!(joining.trouble(FR), "", "another order changes nothing");
    }

    #[test]
    fn the_order_is_kept_while_the_clips_are_joined() {
        let mut joining = joining();
        joining.start();
        assert!(!joining.can_start());
        assert_eq!(joining.shift(0, false), None);
        for (id, progress, shown) in [(5, 0.4, 0.4), (6, 0.9, 0.4)] {
            joining.moved(&JoinProgress { id, progress });
            assert!((joining.progress() - shown).abs() < 1e-9, "{id}");
        }
        assert!(joining.ended(&ended(None)));
    }

    #[test]
    fn a_failure_is_said_and_can_be_tried_again() {
        let mut joining = joining();
        joining.start();
        assert!(!joining.ended(&ended(Some("disk_full"))));
        assert!(joining.can_start());
        assert_ne!(joining.trouble(FR), "");
        joining.start();
        assert_eq!(joining.trouble(FR), "");
        assert!(!joining.ended(&ended(Some(CANCELLED))));
        assert_eq!(joining.trouble(FR), "");
    }
}

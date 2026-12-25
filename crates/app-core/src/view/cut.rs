use palaclips_engine::library::{MIN_EXPORT_SECS, SAME_IMAGE_SECS, UNKNOWN_FPS, WHOLE_SLACK_SECS};

pub use crate::settings::AtCutEnd;

pub const MIN_CUT_SECS: f64 = MIN_EXPORT_SECS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutEdge {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cut {
    pub start: f64,
    pub end: f64,
}

impl Cut {
    pub fn whole(duration: f64) -> Self {
        Self {
            start: 0.0,
            end: duration.max(0.0),
        }
    }

    pub fn is_whole(self, duration: f64) -> bool {
        self.start <= WHOLE_SLACK_SECS && self.end >= duration - WHOLE_SLACK_SECS
    }

    pub fn length(self) -> f64 {
        self.end - self.start
    }

    pub fn edge(self, edge: CutEdge) -> f64 {
        match edge {
            CutEdge::Start => self.start,
            CutEdge::End => self.end,
        }
    }

    pub fn moved(self, edge: CutEdge, seconds: f64, duration: f64) -> Self {
        let seconds = seconds.clamp(0.0, duration.max(0.0));
        match edge {
            CutEdge::Start => Self {
                start: seconds.min(self.end - MIN_CUT_SECS).max(0.0),
                ..self
            },
            CutEdge::End => Self {
                end: seconds.max((self.start + MIN_CUT_SECS).min(duration)),
                ..self
            },
        }
    }

    // The library only knows about how long the clip is: the player tells it exactly.
    pub fn fitted(self, listed: f64, duration: f64) -> Self {
        if self.is_whole(listed) {
            return Self::whole(duration);
        }
        let end = self.end.min(duration);
        Self {
            start: self.start.min(end - MIN_CUT_SECS).max(0.0),
            end,
        }
    }
}

fn rate(fps: f64) -> f64 {
    if fps > 0.0 { fps } else { UNKNOWN_FPS }
}

pub fn frame_secs(fps: f64) -> f64 {
    1.0 / rate(fps)
}

// When the image on the screen at this time begins.
pub fn image_at(seconds: f64, fps: f64) -> f64 {
    ((seconds.max(0.0) + SAME_IMAGE_SECS) * rate(fps)).floor() / rate(fps)
}

// A typed time is rounded to the hundredth: the image it means may begin just after.
pub fn nearest_image(seconds: f64, fps: f64) -> f64 {
    (seconds.max(0.0) * rate(fps)).round() / rate(fps)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Jump {
    StopAt(f64),
    PlayFrom(f64),
}

pub const CUT_ENDS: [AtCutEnd; 3] = [AtCutEnd::Continue, AtCutEnd::Stop, AtCutEnd::Repeat];

impl AtCutEnd {
    pub fn key(self) -> &'static str {
        match self {
            Self::Continue => "player.cutContinue",
            Self::Stop => "player.cutStop",
            Self::Repeat => "player.cutRepeat",
        }
    }

    pub fn changes_the_playback(self) -> bool {
        self != Self::Continue
    }

    // Someone who starts beyond the cut wants to see what is there.
    pub fn after(self, cut: Cut, before: f64, now: f64) -> Option<Jump> {
        if before >= cut.end || now < cut.end {
            return None;
        }
        self.at_end(cut)
    }

    // The last image of the clip is reached before its duration.
    pub fn after_the_clip(self, cut: Cut, duration: f64) -> Option<Jump> {
        (cut.end >= duration - WHOLE_SLACK_SECS)
            .then(|| self.at_end(cut))
            .flatten()
    }

    fn at_end(self, cut: Cut) -> Option<Jump> {
        match self {
            Self::Continue => None,
            Self::Stop => Some(Jump::StopAt(cut.end)),
            Self::Repeat => Some(Jump::PlayFrom(cut.start)),
        }
    }

    pub fn play_from(self, cut: Cut, now: f64, frame: f64) -> Option<f64> {
        (self != Self::Continue && (now - cut.end).abs() < frame).then_some(cut.start)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::view::format::{precise_time, typed_time};

    const DURATION: f64 = 30.0;
    const CUT: Cut = Cut {
        start: 10.0,
        end: 20.0,
    };

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        // Above 100 images a second, two of them can share a hundredth.
        #[test]
        fn a_shown_time_typed_again_means_the_same_image(
            image in 0..400_000_u32,
            fps in prop::sample::select(vec![23.976, 24.0, 25.0, 29.97, 30.0, 59.94, 60.0]),
        ) {
            let begins = f64::from(image) / fps;
            let typed = typed_time(&precise_time(begins, fps)).expect("time");
            prop_assert!((nearest_image(typed, fps) - begins).abs() < 1e-6, "{typed} for {begins}");
        }
    }

    #[test]
    fn each_end_of_cut_choice_has_its_own_words() {
        use crate::i18n::{Language, text};
        for choice in CUT_ENDS {
            assert_eq!(choice.changes_the_playback(), choice != AtCutEnd::Continue);
            for language in Language::ALL {
                let words = text(language, choice.key());
                assert!(!words.is_empty() && words != choice.key(), "{choice:?}");
            }
        }
        let words = CUT_ENDS.map(|choice| text(Language::Fr, choice.key()));
        assert!(words[0] != words[1] && words[1] != words[2] && words[0] != words[2]);
    }

    #[test]
    fn an_edge_stays_in_the_clip_and_half_a_second_from_the_other() {
        for (edge, seconds, expected) in [
            (CutEdge::Start, 12.0, (12.0, 20.0)),
            (CutEdge::Start, 25.0, (19.5, 20.0)),
            (CutEdge::Start, -3.0, (0.0, 20.0)),
            (CutEdge::End, 15.0, (10.0, 15.0)),
            (CutEdge::End, 2.0, (10.0, 10.5)),
            (CutEdge::End, 99.0, (10.0, 30.0)),
        ] {
            let moved = CUT.moved(edge, seconds, DURATION);
            assert_eq!((moved.start, moved.end), expected, "{edge:?} {seconds}");
        }
    }

    #[test]
    fn a_clip_shorter_than_the_smallest_cut_stays_whole() {
        let whole = Cut::whole(0.3);
        for edge in [CutEdge::Start, CutEdge::End] {
            assert_eq!(whole.moved(edge, 0.1, 0.3), whole, "{edge:?}");
        }
    }

    #[test]
    fn the_exact_duration_keeps_a_whole_cut_whole_and_shortens_the_others() {
        assert_eq!(Cut::whole(30.0).fitted(30.0, 30.4), Cut::whole(30.4));
        assert_eq!(CUT.fitted(DURATION, 29.0), CUT);
        let shortened = CUT.fitted(DURATION, 12.0);
        assert_eq!((shortened.start, shortened.end), (10.0, 12.0));
        let pushed = CUT.fitted(DURATION, 10.2);
        assert_eq!((pushed.start, pushed.end), (9.7, 10.2));
    }

    #[test]
    fn a_cut_close_to_both_ends_is_the_whole_clip() {
        let near = Cut {
            start: 0.04,
            end: 29.96,
        };
        assert!(near.is_whole(DURATION));
        assert!(!CUT.is_whole(DURATION));
    }

    #[test]
    fn the_playback_goes_on_stops_or_repeats_at_the_end_of_the_cut() {
        for (choice, expected) in [
            (AtCutEnd::Continue, None),
            (AtCutEnd::Stop, Some(Jump::StopAt(20.0))),
            (AtCutEnd::Repeat, Some(Jump::PlayFrom(10.0))),
        ] {
            assert_eq!(choice.after(CUT, 19.99, 20.01), expected, "{choice:?}");
            assert_eq!(choice.after(CUT, 18.0, 19.0), None, "{choice:?}");
            assert_eq!(choice.after(CUT, 22.0, 23.0), None, "{choice:?}");
        }
    }

    #[test]
    fn the_end_of_the_clip_only_counts_when_the_cut_goes_that_far() {
        let last = Cut { end: 30.0, ..CUT };
        let repeated = AtCutEnd::Repeat.after_the_clip(last, DURATION);
        assert_eq!(repeated, Some(Jump::PlayFrom(10.0)));
        assert_eq!(AtCutEnd::Repeat.after_the_clip(CUT, DURATION), None);
        assert_eq!(AtCutEnd::Continue.after_the_clip(last, DURATION), None);
    }

    #[test]
    fn playing_again_after_the_stop_starts_the_cut_over() {
        let frame = frame_secs(60.0);
        assert_eq!(AtCutEnd::Stop.play_from(CUT, 20.0, frame), Some(10.0));
        assert_eq!(AtCutEnd::Stop.play_from(CUT, 15.0, frame), None);
        assert_eq!(AtCutEnd::Continue.play_from(CUT, 20.0, frame), None);
    }

    #[test]
    fn an_unknown_rate_counts_as_sixty_images_a_second() {
        assert_eq!(frame_secs(0.0), frame_secs(60.0));
        assert_eq!(frame_secs(50.0), 0.02);
    }

    #[test]
    fn a_time_belongs_to_the_image_on_the_screen() {
        for (seconds, image) in [(1.0, 60.0), (1.016, 60.0), (1.016_5, 61.0), (-1.0, 0.0)] {
            assert_eq!(image_at(seconds, 60.0), image / 60.0, "{seconds}");
        }
        for index in 0..5_000 {
            for fps in [23.976, 30.0, 59.94, 60.0, 240.0] {
                let image = f64::from(index) / fps;
                assert_eq!(image_at(image, fps), image, "{index} at {fps}");
            }
        }
    }
}

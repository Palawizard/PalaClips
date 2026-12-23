use std::path::Path;

use palaclips_engine::clock::HNS_PER_SECOND;
use palaclips_engine::replay::MIN_CLIP;
use serde_json::Value;

use crate::i18n::{Language, phrase, text};
use crate::status::{ActiveAlert, AppStatus, CLIP_NOT_LISTED, REPLAY_FAILURES};
use crate::view::alerts::message;
use crate::view::settings::hotkeys::Shortcut;
use crate::view::status::{HintWord, ReplayPhase, words_around_keys};

const SHORTEST_CLIP: u32 = (MIN_CLIP.0 / HNS_PER_SECOND) as u32;
pub const SAVE_FAILURES: [&str; 2] = ["clip_save_failed", "clip_too_short"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Arming,
    Filling(u32),
    Ready,
    Saving,
    Saved,
    Unlisted,
    Failed,
}

// Only a clip saved since the trial began counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TestClip {
    #[default]
    None,
    Written,
    Shown,
    // The gallery cannot show it, and will not without another one.
    Unlisted,
}

// What was raised before is about something else: nothing takes these alerts away.
fn raised_after<'a>(
    status: &'a AppStatus,
    since: u64,
    codes: &'a [&str],
) -> impl DoubleEndedIterator<Item = &'a ActiveAlert> {
    let alerts = status.alerts.iter();
    alerts.filter(move |alert| alert.raised > since && codes.contains(&alert.text.code))
}

pub fn is_left_out(status: &AppStatus, since: u64, path: &str) -> bool {
    let name = Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy());
    raised_after(status, since, &[CLIP_NOT_LISTED])
        .any(|alert| alert.text.params.get("name").and_then(Value::as_str) == name.as_deref())
}

// Once asked for, a replay that is idle again did not start.
pub fn stage(phase: ReplayPhase, asked: bool, buffered: f64, clip: TestClip) -> Stage {
    match (clip, phase) {
        (TestClip::Shown, _) => Stage::Saved,
        (TestClip::Written, _) => Stage::Saving,
        (TestClip::Unlisted, _) => Stage::Unlisted,
        (TestClip::None, ReplayPhase::Error) => Stage::Failed,
        (TestClip::None, ReplayPhase::Idle) if asked => Stage::Failed,
        (TestClip::None, ReplayPhase::Armed) if buffered >= f64::from(SHORTEST_CLIP) => {
            Stage::Ready
        }
        (TestClip::None, ReplayPhase::Armed) => Stage::Filling(buffered.max(0.0) as u32),
        (TestClip::None, _) => Stage::Arming,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Save,
    Retry,
    // Another clip, with the same replay.
    Again,
    Gallery,
}

impl Stage {
    fn text_key(self, shortcut: &Shortcut) -> &'static str {
        match self {
            Self::Arming => "onboarding.test.arming",
            Self::Filling(_) => "onboarding.test.filling",
            Self::Ready if shortcut.keys.is_empty() => "onboarding.test.noKeys",
            Self::Ready if shortcut.taken => "onboarding.test.takenKeys",
            Self::Ready => "onboarding.test.pressKeys",
            Self::Saving => "onboarding.test.saving",
            Self::Saved => "onboarding.test.saved",
            Self::Unlisted => "onboarding.test.unlisted",
            Self::Failed => "onboarding.test.failed",
        }
    }

    pub fn next(self) -> Next {
        match self {
            Self::Arming | Self::Filling(_) | Self::Ready => Next::Save,
            Self::Failed => Next::Retry,
            Self::Unlisted => Next::Again,
            Self::Saving | Self::Saved => Next::Gallery,
        }
    }

    // Once the clip is written, what is left is to end the first launch.
    pub fn is_done(self) -> bool {
        self.next() == Next::Gallery
    }

    // The button stays there while there is nothing to press it for, with the focus it may have.
    pub fn is_busy(self, saving: bool) -> bool {
        match self {
            Self::Arming | Self::Filling(_) => true,
            Self::Ready => saving,
            _ => false,
        }
    }
}

impl Next {
    pub fn label(self, language: Language) -> String {
        let key = match self {
            Self::Save => "onboarding.test.saveNow",
            Self::Retry | Self::Again => "onboarding.test.retry",
            Self::Gallery => "onboarding.test.gallery",
        };
        text(language, key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    // The same sentence, whole for a screen reader and cut around its shortcut for the eyes.
    pub said: String,
    pub words: Vec<HintWord>,
    pub progress: String,
    pub failure: String,
}

pub fn told(
    language: Language,
    stage: Stage,
    (status, since): (&AppStatus, u64),
    shortcut: &Shortcut,
) -> Told {
    let sentence = text(language, stage.text_key(shortcut));
    let keys = shortcut.text();
    let progress = match stage {
        Stage::Filling(seconds) => {
            let named = [
                ("value", seconds.to_string().into()),
                ("total", SHORTEST_CLIP.to_string().into()),
            ];
            phrase(language, "onboarding.test.buffered", &named)
        }
        _ => String::new(),
    };
    let (since, codes): (u64, &[&str]) = match stage {
        // The replay may have stopped before the trial: it is still why it is off.
        Stage::Failed => (0, &REPLAY_FAILURES),
        Stage::Filling(_) | Stage::Ready => (since, &SAVE_FAILURES),
        Stage::Unlisted => (since, &[CLIP_NOT_LISTED]),
        _ => (since, &[]),
    };
    let failure = raised_after(status, since, codes).next_back();
    Told {
        said: sentence.replace("{keys}", &keys),
        words: words_around_keys(
            &sentence,
            Some(keys.as_str()).filter(|keys| !keys.is_empty()),
        ),
        progress,
        failure: failure.map_or_else(String::new, |alert| message(language, &alert.text)),
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::{EngineEvent, Localized, Severity};

    use super::*;
    use crate::status::alert;

    const NO_KEYS: &Shortcut = &Shortcut {
        keys: Vec::new(),
        taken: false,
    };

    #[test]
    fn a_trial_goes_from_the_arming_to_the_saved_clip() {
        let (idle, armed) = (ReplayPhase::Idle, ReplayPhase::Armed);
        for (phase, asked, buffered, clip, expected) in [
            (idle, false, 0.0, TestClip::None, Stage::Arming),
            (
                ReplayPhase::Arming,
                true,
                0.0,
                TestClip::None,
                Stage::Arming,
            ),
            (armed, true, 0.4, TestClip::None, Stage::Filling(0)),
            (armed, true, 2.9, TestClip::None, Stage::Filling(2)),
            (armed, false, 3.0, TestClip::None, Stage::Ready),
            (armed, true, 9.0, TestClip::Written, Stage::Saving),
            (armed, true, 9.0, TestClip::Shown, Stage::Saved),
            (idle, true, 0.0, TestClip::Shown, Stage::Saved),
            (armed, true, 9.0, TestClip::Unlisted, Stage::Unlisted),
        ] {
            assert_eq!(stage(phase, asked, buffered, clip), expected);
        }
    }

    #[test]
    fn a_replay_that_does_not_start_or_stops_may_be_tried_again() {
        for phase in [ReplayPhase::Error, ReplayPhase::Idle] {
            let stage = stage(phase, true, 0.0, TestClip::None);
            assert_eq!(stage, Stage::Failed, "{phase:?}");
            assert_eq!(stage.next(), Next::Retry);
        }
    }

    #[test]
    fn a_failure_is_explained_only_while_it_is_the_one_shown() {
        let mut status = AppStatus::default();
        let reason = Localized::new("replay_arm_failed").with("reason", "no screen");
        let raised: EngineEvent = alert(Severity::Error, reason);
        status.apply(&raised);
        let failure = |status: &AppStatus, since, stage| {
            told(Language::En, stage, (status, since), NO_KEYS).failure
        };
        let failed = failure(&status, status.raised, Stage::Failed);
        assert!(failed.contains("no screen"), "{failed}");
        assert_eq!(failure(&status, 0, Stage::Ready), "");
        let refused = Localized::new("clip_save_failed").with("reason", "disk full");
        status.apply(&alert(Severity::Error, refused));
        let ready = failure(&status, 0, Stage::Ready);
        assert!(ready.contains("disk full"), "{ready}");
        assert_eq!(failure(&status, 0, Stage::Saving), "");
        let before = status.raised;
        assert_eq!(failure(&status, before, Stage::Ready), "", "an older save");
        let short = Localized::new("clip_too_short").with("seconds", 3);
        status.apply(&alert(Severity::Info, short));
        let ready = failure(&status, before, Stage::Ready);
        assert!(ready.starts_with("Nothing new"), "{ready}");
        assert_eq!(failure(&AppStatus::default(), 0, Stage::Failed), "");
    }

    #[test]
    fn a_clip_left_out_of_the_gallery_is_the_one_of_the_trial() {
        let mut status = AppStatus::default();
        let named = Localized::new(CLIP_NOT_LISTED).with("name", "essai.mp4");
        status.apply(&alert(Severity::Warning, named.with("reason", "no video")));
        assert!(is_left_out(&status, 0, r"D:\Clips\Jeu\essai.mp4"));
        assert!(!is_left_out(&status, 0, r"D:\Clips\Jeu\autre.mp4"));
        assert!(!is_left_out(
            &status,
            status.raised,
            r"D:\Clips\Jeu\essai.mp4"
        ));
        let told = told(Language::En, Stage::Unlisted, (&status, 0), NO_KEYS);
        assert!(told.failure.contains("no video"), "{}", told.failure);
        assert_eq!(Stage::Unlisted.next(), Next::Again);
    }

    #[test]
    fn the_button_waits_for_the_first_seconds_then_for_the_clip_it_asked_for() {
        for (stage, saving, busy) in [
            (Stage::Arming, false, true),
            (Stage::Filling(2), false, true),
            (Stage::Ready, false, false),
            (Stage::Ready, true, true),
            (Stage::Failed, true, false),
            (Stage::Saved, false, false),
        ] {
            assert_eq!(stage.is_busy(saving), busy, "{stage:?} {saving}");
        }
        assert_eq!(Stage::Filling(2).next(), Next::Save);
        for (stage, done) in [
            (Stage::Ready, false),
            (Stage::Unlisted, false),
            (Stage::Failed, false),
            (Stage::Saving, true),
            (Stage::Saved, true),
        ] {
            assert_eq!(stage.is_done(), done, "{stage:?}");
        }
    }

    #[test]
    fn the_shortcut_is_said_in_its_sentence_and_the_button_alone_without_one() {
        let status = AppStatus::default();
        for language in [Language::Fr, Language::En] {
            let keys = ["Alt".to_owned(), "F10".to_owned()];
            let ready = |taken| {
                let keys = keys.to_vec();
                let shortcut = Shortcut { keys, taken };
                told(language, Stage::Ready, (&status, 0), &shortcut)
            };
            for told in [ready(false), ready(true)] {
                assert!(told.said.contains("Alt+F10") && !told.said.contains('{'));
                let keys: Vec<&HintWord> = told.words.iter().filter(|word| word.key).collect();
                assert_eq!(keys.len(), 1);
                assert_eq!(keys[0].text, "Alt+F10");
            }
            assert_ne!(ready(false).said, ready(true).said, "taken by another app");
            let none = told(language, Stage::Ready, (&status, 0), NO_KEYS);
            assert_eq!(none.said, text(language, "onboarding.test.noKeys"));
            assert!(none.words.iter().all(|word| !word.key));
        }
        assert_eq!(
            told(Language::Fr, Stage::Filling(2), (&status, 0), NO_KEYS).progress,
            "2 / 3 s"
        );
    }
}

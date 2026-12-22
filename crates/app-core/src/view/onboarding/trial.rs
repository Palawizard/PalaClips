use crate::i18n::{Language, phrase, text};
use crate::status::{AppStatus, REPLAY_FAILURES};
use crate::view::alerts::message;
use crate::view::status::{HintWord, ReplayPhase, words_around_keys};

const SHORTEST_CLIP: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Arming,
    Filling(u32),
    Ready,
    Saving,
    Saved,
    Failed,
}

// Only a clip saved since the trial began counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TestClip {
    #[default]
    None,
    Written,
    Shown,
}

// Once asked for, a replay that is idle again did not start.
pub fn stage(phase: ReplayPhase, asked: bool, buffered: f64, clip: TestClip) -> Stage {
    match (clip, phase) {
        (TestClip::Shown, _) => Stage::Saved,
        (TestClip::Written, _) => Stage::Saving,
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
    Gallery,
}

impl Stage {
    fn text_key(self, has_keys: bool) -> &'static str {
        match self {
            Self::Arming => "onboarding.test.arming",
            Self::Filling(_) => "onboarding.test.filling",
            Self::Ready if has_keys => "onboarding.test.pressKeys",
            Self::Ready => "onboarding.test.noKeys",
            Self::Saving => "onboarding.test.saving",
            Self::Saved => "onboarding.test.saved",
            Self::Failed => "onboarding.test.failed",
        }
    }

    pub fn next(self) -> Option<Next> {
        match self {
            Self::Arming | Self::Filling(_) => None,
            Self::Ready => Some(Next::Save),
            Self::Failed => Some(Next::Retry),
            Self::Saving | Self::Saved => Some(Next::Gallery),
        }
    }
}

impl Next {
    pub fn label(self, language: Language) -> String {
        let key = match self {
            Self::Save => "onboarding.test.saveNow",
            Self::Retry => "onboarding.test.retry",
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

pub fn told(language: Language, stage: Stage, status: &AppStatus, keys: Option<&str>) -> Told {
    let sentence = text(language, stage.text_key(keys.is_some()));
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
    let mut alerts = status.alerts.iter();
    let failure = alerts.find(|alert| match stage {
        Stage::Failed => REPLAY_FAILURES.contains(&alert.text.code),
        Stage::Filling(_) | Stage::Ready => alert.text.code == "clip_save_failed",
        _ => false,
    });
    Told {
        said: sentence.replace("{keys}", keys.unwrap_or_default()),
        words: words_around_keys(&sentence, keys),
        progress,
        failure: failure.map_or_else(String::new, |alert| message(language, &alert.text)),
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::{EngineEvent, Localized, Severity};

    use super::*;
    use crate::status::alert;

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
        ] {
            assert_eq!(stage(phase, asked, buffered, clip), expected);
        }
    }

    #[test]
    fn a_replay_that_does_not_start_or_stops_may_be_tried_again() {
        for phase in [ReplayPhase::Error, ReplayPhase::Idle] {
            let stage = stage(phase, true, 0.0, TestClip::None);
            assert_eq!(stage, Stage::Failed, "{phase:?}");
            assert_eq!(stage.next(), Some(Next::Retry));
        }
    }

    #[test]
    fn a_failure_is_explained_only_while_it_is_the_one_shown() {
        let mut status = AppStatus::default();
        let reason = Localized::new("replay_arm_failed").with("reason", "no screen");
        let raised: EngineEvent = alert(Severity::Error, reason);
        status.apply(&raised);
        let failed = told(Language::En, Stage::Failed, &status, None);
        assert!(failed.failure.contains("no screen"), "{}", failed.failure);
        assert_eq!(told(Language::En, Stage::Ready, &status, None).failure, "");
        let refused = Localized::new("clip_save_failed").with("reason", "disk full");
        status.apply(&alert(Severity::Error, refused));
        let ready = told(Language::En, Stage::Ready, &status, None);
        assert!(ready.failure.contains("disk full"), "{}", ready.failure);
        let quiet = told(Language::En, Stage::Failed, &AppStatus::default(), None);
        assert_eq!(quiet.failure, "");
    }

    #[test]
    fn the_shortcut_is_said_in_its_sentence_and_the_button_alone_without_one() {
        let status = AppStatus::default();
        for language in [Language::Fr, Language::En] {
            let ready = told(language, Stage::Ready, &status, Some("Alt+F10"));
            assert!(ready.said.contains("Alt+F10") && !ready.said.contains('{'));
            let keys: Vec<&HintWord> = ready.words.iter().filter(|word| word.key).collect();
            assert_eq!(keys.len(), 1);
            assert_eq!(keys[0].text, "Alt+F10");
            let none = told(language, Stage::Ready, &status, None);
            assert_eq!(none.said, text(language, "onboarding.test.noKeys"));
            assert!(none.words.iter().all(|word| !word.key));
        }
        assert_eq!(
            told(Language::Fr, Stage::Filling(2), &status, None).progress,
            "2 / 3 s"
        );
    }
}

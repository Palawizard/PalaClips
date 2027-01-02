use palaclips_engine::EngineConfig;

use crate::i18n::{Language, phrase, text};

pub mod checks;
pub mod choices;
pub mod summary;
pub mod trial;

// In the order they are asked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Question {
    Screen,
    Microphone,
    Voice,
    Mix,
    Duration,
    Storage,
    Folder,
    Discord,
    Hotkey,
}

const QUESTIONS: [Question; 9] = [
    Question::Screen,
    Question::Microphone,
    Question::Voice,
    Question::Mix,
    Question::Duration,
    Question::Storage,
    Question::Folder,
    Question::Discord,
    Question::Hotkey,
];

pub fn questions(config: &EngineConfig) -> Vec<Question> {
    let asked =
        |question: &Question| *question != Question::Voice || config.audio.record_microphone;
    QUESTIONS.into_iter().filter(asked).collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Loading,
    Checks,
    Question(Question),
    Summary,
    Trial,
}

impl Step {
    pub fn title(self, language: Language, config: &EngineConfig) -> String {
        let key = match self {
            Self::Loading => return String::new(),
            Self::Checks => "onboarding.checks.title",
            Self::Question(Question::Screen) => "onboarding.screen.question",
            Self::Question(Question::Microphone) => "onboarding.mic.question",
            Self::Question(Question::Voice) => "onboarding.voice.question",
            Self::Question(Question::Mix) => "onboarding.mix.question",
            Self::Question(Question::Duration) => "onboarding.duration.question",
            Self::Question(Question::Storage) => "onboarding.storage.question",
            Self::Question(Question::Folder) => "onboarding.folder.question",
            Self::Question(Question::Discord) => "onboarding.discord.question",
            Self::Question(Question::Hotkey) => "onboarding.hotkey.question",
            Self::Summary => "onboarding.summary.title",
            Self::Trial => "onboarding.test.title",
        };
        let mix = config.audio.full_mix_title();
        phrase(language, key, &[("name", mix.into())])
    }

    pub fn hint(self, language: Language) -> String {
        match self {
            Self::Question(Question::Screen) => text(language, "onboarding.screen.hint"),
            Self::Question(Question::Discord) => text(language, "onboarding.discord.hint"),
            Self::Trial => text(language, "onboarding.test.stays"),
            _ => String::new(),
        }
    }
}

// What leads on from a screen: nothing, when picking an answer does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exits {
    pub forward: String,
    pub aside: String,
}

impl Exits {
    pub fn new(language: Language, step: Step, detailed: bool, blocked: bool) -> Self {
        let (forward, aside) = match step {
            Step::Checks if !blocked => ("onboarding.checks.continueAnyway", None),
            Step::Question(Question::Screen) => ("onboarding.next", None),
            Step::Question(_) if detailed => ("onboarding.next", None),
            Step::Summary => (
                "onboarding.summary.confirm",
                Some("onboarding.summary.manual"),
            ),
            Step::Trial => ("onboarding.finish", None),
            _ => return Self::default(),
        };
        let words = |key| text(language, key);
        Self {
            forward: words(forward),
            aside: aside.map(words).unwrap_or_default(),
        }
    }
}

// A question reopened from the summary leads back to it. The one shown may no longer be asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Journey {
    step: Step,
    editing: bool,
}

impl Journey {
    pub fn step(self) -> Step {
        self.step
    }

    // Asked again from the summary: an answer is already there.
    pub fn is_editing(self) -> bool {
        self.editing
    }

    pub fn checked(&mut self, trouble: bool) {
        if self.step == Step::Loading {
            self.step = if trouble {
                Step::Checks
            } else {
                Step::Question(Question::Screen)
            };
        }
    }

    pub fn advance(&mut self, config: &EngineConfig) {
        let next = match self.step {
            _ if self.editing => Step::Summary,
            Step::Question(question) => {
                let mut asked = questions(config).into_iter();
                let next = asked.find(|other| *other > question);
                next.map_or(Step::Summary, Step::Question)
            }
            Step::Checks => Step::Question(Question::Screen),
            Step::Summary => Step::Trial,
            Step::Loading | Step::Trial => return,
        };
        self.go(next);
    }

    fn previous(self, config: &EngineConfig) -> Option<Step> {
        if self.editing {
            return Some(Step::Summary);
        }
        let mut asked = questions(config).into_iter();
        match self.step {
            Step::Loading | Step::Checks => None,
            Step::Question(question) => asked.rfind(|other| *other < question).map(Step::Question),
            Step::Summary => asked.next_back().map(Step::Question),
            Step::Trial => Some(Step::Summary),
        }
    }

    pub fn back(&mut self, config: &EngineConfig) -> bool {
        let Some(previous) = self.previous(config) else {
            return false;
        };
        self.go(previous);
        true
    }

    fn go(&mut self, step: Step) {
        *self = Self {
            step,
            editing: false,
        };
    }

    pub fn edit(&mut self, question: Question) {
        *self = Self {
            step: Step::Question(question),
            editing: true,
        };
    }

    pub fn back_label(self, language: Language, config: &EngineConfig) -> Option<String> {
        self.previous(config)?;
        let key = if self.editing {
            "onboarding.backToSummary"
        } else {
            "onboarding.back"
        };
        Some(text(language, key))
    }

    pub fn progress(self, language: Language, config: &EngineConfig) -> Option<String> {
        let Step::Question(question) = self.step else {
            return None;
        };
        let questions = questions(config);
        let place = questions.iter().filter(|other| **other <= question);
        let named = [
            ("step", place.count().to_string().into()),
            ("total", questions.len().to_string().into()),
        ];
        Some(phrase(language, "onboarding.progress", &named))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(record_microphone: bool) -> EngineConfig {
        let mut config = EngineConfig::default();
        config.audio.record_microphone = record_microphone;
        config
    }

    fn at(step: Step) -> Journey {
        Journey {
            step,
            editing: false,
        }
    }

    #[test]
    fn the_checks_are_shown_only_when_something_is_wrong() {
        let mut journey = Journey::default();
        assert_eq!(journey.step(), Step::Loading);
        journey.checked(false);
        assert_eq!(journey.step(), Step::Question(Question::Screen));
        let mut journey = Journey::default();
        journey.checked(true);
        assert_eq!(journey.step(), Step::Checks);
        journey.checked(false);
        assert_eq!(journey.step(), Step::Checks, "a late answer moves nothing");
        journey.advance(&config(true));
        assert_eq!(journey.step(), Step::Question(Question::Screen));
    }

    #[test]
    fn every_question_is_asked_then_the_summary_then_the_trial() {
        for (record, total) in [(true, 9), (false, 8)] {
            let config = config(record);
            let mut journey = at(Step::Question(Question::Screen));
            let mut asked = 0;
            while let Step::Question(question) = journey.step() {
                asked += 1;
                assert!(record || question != Question::Voice);
                let progress = journey.progress(Language::Fr, &config);
                assert_eq!(progress, Some(format!("{asked} sur {total}")));
                journey.advance(&config);
            }
            assert_eq!((asked, journey.step()), (total, Step::Summary));
            assert_eq!(journey.progress(Language::Fr, &config), None);
            journey.advance(&config);
            assert_eq!(journey.step(), Step::Trial);
            journey.advance(&config);
            assert_eq!(journey.step(), Step::Trial);
        }
    }

    #[test]
    fn a_screen_leads_on_by_a_button_only_when_no_answer_does() {
        let microphone = Step::Question(Question::Microphone);
        for (step, detailed, blocked, forward) in [
            (Step::Loading, false, false, ""),
            (Step::Checks, false, false, "Continue anyway"),
            (Step::Checks, false, true, ""),
            (Step::Question(Question::Screen), false, false, "Continue"),
            (microphone, false, false, ""),
            (microphone, true, false, "Continue"),
            (Step::Summary, false, false, "Looks good"),
            (Step::Trial, false, false, "Finish"),
        ] {
            let exits = Exits::new(Language::En, step, detailed, blocked);
            assert_eq!(exits.forward, forward, "{step:?}");
            assert_eq!(exits.aside.is_empty(), step != Step::Summary);
        }
    }

    #[test]
    fn going_back_takes_the_same_way_up_to_the_first_question() {
        let config = config(false);
        let mut journey = at(Step::Trial);
        let mut seen = Vec::new();
        while journey.back(&config) {
            seen.push(journey.step());
        }
        let mut expected = vec![Step::Summary];
        let questions = questions(&config).into_iter().rev();
        expected.extend(questions.map(Step::Question));
        assert_eq!(seen, expected);
        assert_eq!(journey.back_label(Language::Fr, &config), None);
        assert!(!at(Step::Checks).back(&config));
    }

    #[test]
    fn a_question_that_is_no_longer_asked_leads_both_ways() {
        let config = config(false);
        let voice = at(Step::Question(Question::Voice));
        let progress = voice.progress(Language::Fr, &config);
        assert_eq!(progress.as_deref(), Some("2 sur 8"));
        assert!(voice.back_label(Language::Fr, &config).is_some());
        let mut journey = voice;
        journey.advance(&config);
        assert_eq!(journey.step(), Step::Question(Question::Mix));
        let mut journey = voice;
        assert!(journey.back(&config));
        assert_eq!(journey.step(), Step::Question(Question::Microphone));
    }

    #[test]
    fn a_question_reopened_from_the_summary_leads_back_to_it() {
        let config = config(true);
        for forward in [true, false] {
            let mut journey = at(Step::Summary);
            journey.edit(Question::Screen);
            let label = journey.back_label(Language::Fr, &config);
            assert_eq!(label.as_deref(), Some("Retour au récapitulatif"));
            if forward {
                journey.advance(&config);
            } else {
                assert!(journey.back(&config));
            }
            assert_eq!(journey.step(), Step::Summary);
            let label = journey.back_label(Language::Fr, &config);
            assert_eq!(label.as_deref(), Some("Retour"));
        }
    }

    #[test]
    fn a_question_about_the_mix_names_its_track() {
        let mut config = config(true);
        config.audio.full_mix_label = Some("Tout".into());
        let title = |question| Step::Question(question).title(Language::Fr, &config);
        assert_eq!(title(Question::Mix), "Que mettre dans la piste Tout ?");
        assert!(title(Question::Voice).contains("Tout"));
        assert_eq!(Step::Loading.title(Language::Fr, &config), "");
        assert_ne!(Step::Question(Question::Screen).hint(Language::En), "");
        assert_eq!(Step::Summary.hint(Language::En), "");
        assert!(Step::Trial.hint(Language::En).contains("keeps running"));
    }
}

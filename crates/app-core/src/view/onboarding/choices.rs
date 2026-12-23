use palaclips_engine::EngineConfig;
use palaclips_engine::config::ReplayStorage;
use palaclips_engine::encode::Size;
use palaclips_engine::engine::{ReplayEstimate, estimate_replay_of};
use palaclips_engine::events::Localized;
use palaclips_engine::sources::AudioDevice;
use serde_json::Value;

use super::Question;
use crate::i18n::{Language, phrase, text};
use crate::view::audio::microphone_choice;
use crate::view::format::{UNKNOWN, bytes};
use crate::view::last_list::LastList;
use crate::view::settings::quality::duration;
use crate::view::steps::Step;

const DURATIONS: [u32; 4] = [30, 60, 120, 300];
const ADVISED_DURATION: u32 = 60;
// A longer replay would take too much memory next to a game.
const MEMORY_UP_TO: u32 = 120;
pub const DEFAULT_SAVE_KEYS: &str = "Alt+F10";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Microphone(bool),
    Voice(bool),
    WholeDesktop(bool),
    Duration(u32),
    Storage(ReplayStorage),
    KeepFolder,
    PickFolder,
    DefaultKeys,
    OtherKeys,
}

impl Answer {
    // None for what is not kept with the settings of the engine, or not known yet.
    pub fn over(self, config: &EngineConfig) -> Option<EngineConfig> {
        let mut next = config.clone();
        match self {
            Self::Microphone(record) => next.audio.record_microphone = record,
            Self::Voice(mixed) => next.audio.microphone_in_full_mix = mixed,
            Self::WholeDesktop(mixed) => next.audio.desktop_in_full_mix = mixed,
            Self::Duration(seconds) => {
                next.replay.duration_secs = seconds;
                if seconds > MEMORY_UP_TO {
                    next.replay.storage = ReplayStorage::Disk;
                }
            }
            Self::Storage(storage) => next.replay.storage = storage,
            Self::KeepFolder | Self::PickFolder | Self::DefaultKeys | Self::OtherKeys => {
                return None;
            }
        }
        Some(next)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub answer: Answer,
    pub label: String,
    pub detail: String,
    pub recommended: bool,
}

impl Choice {
    // The badge comes first: it is what tells the cards apart.
    pub fn description(&self, language: Language) -> String {
        if !self.recommended {
            return self.detail.clone();
        }
        let badge = text(language, "onboarding.recommended");
        format!("{badge}. {}", self.detail)
    }
}

// Every shortcut is registered again at once: the one refused may be another one.
pub fn default_keys_taken(refused: &Localized) -> bool {
    let keys = refused.params.get("keys").and_then(Value::as_str);
    refused.code == "hotkeys_taken"
        && keys.is_some_and(|keys| keys.split(", ").any(|keys| keys == DEFAULT_SAVE_KEYS))
}

// The keyboard enters a question by its recommended answer.
pub fn first_stop(choices: &[Choice]) -> usize {
    let recommended = choices.iter().position(|choice| choice.recommended);
    recommended.unwrap_or_default()
}

// The arrows go round the cards.
pub fn neighbour(cards: usize, from: usize, step: Step) -> usize {
    let by = match step {
        Step::Right | Step::Down => 1,
        Step::Left | Step::Up => cards.saturating_sub(1),
    };
    (from + by) % cards.max(1)
}

pub fn microphone_name(
    language: Language,
    config: &EngineConfig,
    inputs: &LastList<AudioDevice>,
) -> String {
    let (chosen, devices) = (microphone_choice(&config.audio), inputs.items());
    let found = devices.iter().find(|device| device.id == chosen);
    let found = found.or_else(|| devices.iter().find(|device| device.default));
    let unnamed = if inputs.is_known() && devices.is_empty() {
        "onboarding.mic.none"
    } else {
        "settings.audio.defaultDevice"
    };
    found.map_or_else(|| text(language, unnamed), |device| device.name.clone())
}

#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub language: Language,
    pub config: &'a EngineConfig,
    pub clips_dir: &'a str,
    pub inputs: &'a LastList<AudioDevice>,
    // Of the screen being captured: what it weighs follows from its size.
    pub estimate: Option<&'a ReplayEstimate>,
    // The clips folder could not be written to.
    pub folder_refused: bool,
}

impl Facts<'_> {
    fn size(&self, seconds: u32) -> Option<String> {
        let estimate = self.estimate?;
        let mut config = self.config.clone();
        config.replay.duration_secs = seconds;
        let source = Size::new(estimate.source_width, estimate.source_height);
        let weight = estimate_replay_of(&config, source).bytes;
        Some(bytes(self.language, weight, 0))
    }

    fn choice(&self, answer: Answer, label: &str, detail: &str) -> Choice {
        Choice {
            answer,
            label: text(self.language, label),
            detail: text(self.language, detail),
            recommended: false,
        }
    }

    fn microphone(&self) -> Vec<Choice> {
        let (yes, no) = (Answer::Microphone(true), Answer::Microphone(false));
        let device = microphone_name(self.language, self.config, self.inputs);
        let named = [("device", device.into())];
        let detail = phrase(self.language, "onboarding.mic.yesDetail", &named);
        vec![
            Choice {
                detail,
                recommended: true,
                ..self.choice(yes, "onboarding.mic.yes", "onboarding.mic.yesDetail")
            },
            self.choice(no, "onboarding.mic.no", "onboarding.mic.noDetail"),
        ]
    }

    fn pair(&self, advised: (Answer, [&str; 2]), other: (Answer, [&str; 2])) -> Vec<Choice> {
        let (answer, [label, detail]) = advised;
        let advised = Choice {
            recommended: true,
            ..self.choice(answer, label, detail)
        };
        let (answer, [label, detail]) = other;
        vec![advised, self.choice(answer, label, detail)]
    }

    fn durations(&self) -> Vec<Choice> {
        let of = |seconds| {
            let size = self.size(seconds);
            let detail = size.map(|size| {
                let named = [("size", size.into())];
                phrase(self.language, "onboarding.duration.detail", &named)
            });
            Choice {
                answer: Answer::Duration(seconds),
                label: duration(self.language, seconds),
                detail: detail.unwrap_or_else(|| UNKNOWN.to_owned()),
                recommended: seconds == ADVISED_DURATION,
            }
        };
        DURATIONS.into_iter().map(of).collect()
    }

    fn storages(&self) -> Vec<Choice> {
        let seconds = self.config.replay.duration_secs;
        let size = self.size(seconds);
        let of = |storage, label, [sized, plain]: [&str; 2]| Choice {
            answer: Answer::Storage(storage),
            label: text(self.language, label),
            detail: size.as_deref().map_or_else(
                || text(self.language, plain),
                |size| phrase(self.language, sized, &[("size", size.into())]),
            ),
            recommended: (storage == ReplayStorage::Disk) == (seconds > MEMORY_UP_TO),
        };
        vec![
            of(
                ReplayStorage::Ram,
                "onboarding.storage.ram",
                [
                    "onboarding.storage.ramDetail",
                    "onboarding.storage.ramNoSize",
                ],
            ),
            of(
                ReplayStorage::Disk,
                "onboarding.storage.disk",
                [
                    "onboarding.storage.diskDetail",
                    "onboarding.storage.diskNoSize",
                ],
            ),
        ]
    }

    fn folders(&self) -> Vec<Choice> {
        let pick = ["onboarding.folder.pick", "onboarding.folder.pickDetail"];
        vec![
            Choice {
                answer: Answer::KeepFolder,
                label: text(self.language, "onboarding.folder.keep"),
                detail: self.clips_dir.to_owned(),
                recommended: !self.folder_refused,
            },
            Choice {
                recommended: self.folder_refused,
                ..self.choice(Answer::PickFolder, pick[0], pick[1])
            },
        ]
    }

    fn shortcuts(&self) -> Vec<Choice> {
        let other = ["onboarding.hotkey.custom", "onboarding.hotkey.customDetail"];
        vec![
            Choice {
                answer: Answer::DefaultKeys,
                label: DEFAULT_SAVE_KEYS.to_owned(),
                detail: text(self.language, "onboarding.hotkey.defaultDetail"),
                recommended: true,
            },
            self.choice(Answer::OtherKeys, other[0], other[1]),
        ]
    }

    // The screens have their own cards, with what they show.
    pub fn choices(&self, question: Question) -> Vec<Choice> {
        match question {
            Question::Screen => Vec::new(),
            Question::Microphone => self.microphone(),
            Question::Voice => self.pair(
                (
                    Answer::Voice(true),
                    ["onboarding.voice.yes", "onboarding.voice.yesDetail"],
                ),
                (
                    Answer::Voice(false),
                    ["onboarding.voice.no", "onboarding.voice.noDetail"],
                ),
            ),
            Question::Mix => self.pair(
                (
                    Answer::WholeDesktop(false),
                    ["onboarding.mix.chosen", "onboarding.mix.chosenDetail"],
                ),
                (
                    Answer::WholeDesktop(true),
                    ["onboarding.mix.desktop", "onboarding.mix.desktopDetail"],
                ),
            ),
            Question::Duration => self.durations(),
            Question::Storage => self.storages(),
            Question::Folder => self.folders(),
            Question::Hotkey => self.shortcuts(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISK: Answer = Answer::Storage(ReplayStorage::Disk);
    const MEMORY: Answer = Answer::Storage(ReplayStorage::Ram);

    fn device(id: &str, name: &str, default: bool) -> AudioDevice {
        AudioDevice {
            id: id.into(),
            name: name.into(),
            default,
        }
    }

    static UNREAD: LastList<AudioDevice> = LastList::unread();

    fn facts<'a>(config: &'a EngineConfig, estimate: Option<&'a ReplayEstimate>) -> Facts<'a> {
        Facts {
            language: Language::Fr,
            config,
            clips_dir: r"D:\Clips",
            inputs: &UNREAD,
            estimate,
            folder_refused: false,
        }
    }

    fn advised(choices: &[Choice]) -> Answer {
        let advised: Vec<&Choice> = choices.iter().filter(|c| c.recommended).collect();
        assert_eq!(advised.len(), 1, "{choices:?}");
        assert_eq!(&choices[first_stop(choices)], advised[0]);
        advised[0].answer
    }

    #[test]
    fn the_arrows_go_round_the_cards() {
        for (from, step, expected) in [
            (0, Step::Down, 1),
            (3, Step::Right, 0),
            (0, Step::Left, 3),
            (2, Step::Up, 1),
        ] {
            assert_eq!(neighbour(4, from, step), expected);
        }
    }

    #[test]
    fn every_question_but_the_screen_recommends_a_single_answer() {
        let config = EngineConfig::default();
        let facts = facts(&config, None);
        assert!(facts.choices(Question::Screen).is_empty());
        for (question, expected) in [
            (Question::Microphone, Answer::Microphone(true)),
            (Question::Voice, Answer::Voice(true)),
            (Question::Mix, Answer::WholeDesktop(false)),
            (Question::Duration, Answer::Duration(60)),
            (Question::Storage, MEMORY),
            (Question::Folder, Answer::KeepFolder),
            (Question::Hotkey, Answer::DefaultKeys),
        ] {
            assert_eq!(advised(&facts.choices(question)), expected);
        }
    }

    #[test]
    fn a_folder_that_takes_no_file_is_not_the_advised_one() {
        let config = EngineConfig::default();
        let facts = Facts {
            folder_refused: true,
            ..facts(&config, None)
        };
        let choices = facts.choices(Question::Folder);
        assert_eq!(advised(&choices), Answer::PickFolder);
    }

    #[test]
    fn each_card_gives_the_answer_it_says() {
        let config = EngineConfig::default();
        let facts = facts(&config, None);
        let microphone = [Answer::Microphone(true), Answer::Microphone(false)];
        let voice = [Answer::Voice(true), Answer::Voice(false)];
        let mix = [Answer::WholeDesktop(false), Answer::WholeDesktop(true)];
        let cards: [(Question, &[&str], &[Answer]); 7] = [
            (Question::Microphone, &["Oui", "Non"], &microphone),
            (Question::Voice, &["Oui", "Non"], &voice),
            (
                Question::Mix,
                &["Les pistes enregistrées", "Tout le son du PC"],
                &mix,
            ),
            (
                Question::Duration,
                &["30 s", "1 min", "2 min", "5 min"],
                &[30, 60, 120, 300].map(Answer::Duration),
            ),
            (
                Question::Storage,
                &["En mémoire (RAM)", "Sur le disque"],
                &[MEMORY, DISK],
            ),
            (
                Question::Folder,
                &["Garder ce dossier", "Choisir un autre dossier…"],
                &[Answer::KeepFolder, Answer::PickFolder],
            ),
            (
                Question::Hotkey,
                &["Alt+F10", "Une autre combinaison"],
                &[Answer::DefaultKeys, Answer::OtherKeys],
            ),
        ];
        for (question, labels, answers) in cards {
            let choices = facts.choices(question);
            let shown: Vec<&str> = choices.iter().map(|card| card.label.as_str()).collect();
            let given: Vec<Answer> = choices.iter().map(|card| card.answer).collect();
            assert_eq!((shown.as_slice(), given.as_slice()), (labels, answers));
        }
    }

    #[test]
    fn an_answer_changes_only_what_it_is_about() {
        let config = EngineConfig::default();
        let answers: [(Answer, fn(&mut EngineConfig)); 5] = [
            (Answer::Microphone(false), |config| {
                assert!(!std::mem::replace(
                    &mut config.audio.record_microphone,
                    true
                ));
            }),
            (Answer::Voice(false), |config| {
                assert!(!std::mem::replace(
                    &mut config.audio.microphone_in_full_mix,
                    true
                ));
            }),
            (Answer::WholeDesktop(true), |config| {
                assert!(std::mem::take(&mut config.audio.desktop_in_full_mix));
            }),
            (Answer::Duration(30), |config| {
                assert_eq!(std::mem::replace(&mut config.replay.duration_secs, 60), 30);
            }),
            (DISK, |config| {
                let storage = std::mem::replace(&mut config.replay.storage, ReplayStorage::Ram);
                assert_eq!(storage, ReplayStorage::Disk);
            }),
        ];
        for (answer, put_back) in answers {
            let mut next = answer.over(&config).expect("kept with the settings");
            put_back(&mut next);
            assert_eq!(next, config, "{answer:?}");
        }
        for answer in [
            Answer::KeepFolder,
            Answer::PickFolder,
            Answer::DefaultKeys,
            Answer::OtherKeys,
        ] {
            assert_eq!(answer.over(&config), None);
        }
    }

    #[test]
    fn a_long_replay_goes_to_the_disk_and_a_short_one_stays_where_it_was() {
        let config = EngineConfig::default();
        for (seconds, expected) in [(120, ReplayStorage::Ram), (300, ReplayStorage::Disk)] {
            let next = Answer::Duration(seconds).over(&config).expect("config");
            assert_eq!(next.replay.storage, expected, "{seconds}");
        }
        let long = Answer::Duration(300).over(&config).expect("config");
        assert_eq!(
            advised(&facts(&long, None).choices(Question::Storage)),
            DISK
        );
        let short = Answer::Duration(60).over(&long).expect("config");
        assert_eq!(short.replay.storage, ReplayStorage::Disk);
        let choices = facts(&short, None).choices(Question::Storage);
        assert_eq!(advised(&choices), MEMORY);
    }

    #[test]
    fn each_duration_says_what_it_weighs_once_the_screen_is_measured() {
        let config = EngineConfig::default();
        let details = |estimate| -> Vec<String> {
            let choices = facts(&config, estimate).choices(Question::Duration);
            choices.into_iter().map(|choice| choice.detail).collect()
        };
        assert_eq!(details(None), [UNKNOWN; 4]);
        let estimate = estimate_replay_of(&config, Size::new(2560, 1440));
        let told = details(Some(&estimate));
        let minute = bytes(Language::Fr, estimate.bytes, 0);
        assert_eq!(told[1], format!("Environ {minute}"));
        let mut distinct = told.clone();
        distinct.dedup();
        assert_eq!(distinct, told);
        let choices = facts(&config, Some(&estimate)).choices(Question::Storage);
        assert!(choices.iter().all(|choice| choice.detail.contains(&minute)));
        let choices = facts(&config, None).choices(Question::Storage);
        let told = choices.iter().map(|choice| choice.detail.as_str());
        let told: Vec<&str> = told.collect();
        assert!(told.iter().all(|told| !told.contains(UNKNOWN)), "{told:?}");
        assert_ne!(told[0], told[1]);
    }

    #[test]
    fn the_microphone_that_will_be_recorded_is_named() {
        let mut config = EngineConfig::default();
        let listed = |devices: Vec<AudioDevice>| {
            let mut list = LastList::default();
            list.answered(Ok(devices));
            list
        };
        let inputs = listed(vec![
            device("a", "Casque", false),
            device("b", "Webcam", true),
        ]);
        let name = |config: &EngineConfig, inputs| microphone_name(Language::En, config, inputs);
        assert_eq!(name(&config, &inputs), "Webcam");
        config.audio.microphone_device_id = Some("a".into());
        assert_eq!(name(&config, &inputs), "Casque");
        config.audio.microphone_device_id = Some("unplugged".into());
        assert_eq!(name(&config, &inputs), "Webcam");
        let default = text(Language::En, "settings.audio.defaultDevice");
        let mut unread = LastList::default();
        unread.answered(Err(Localized::new("internal_error")));
        assert_eq!(name(&config, &unread), default, "nothing is said missing");
        let none = text(Language::En, "onboarding.mic.none");
        assert_eq!(name(&config, &listed(Vec::new())), none);
        let facts = Facts {
            inputs: &inputs,
            ..facts(&config, None)
        };
        let yes = &facts.choices(Question::Microphone)[0];
        assert!(yes.detail.contains("Webcam"));
        let said = yes.description(Language::Fr);
        assert_eq!(said, format!("Conseillé. {}", yes.detail));
        let no = &facts.choices(Question::Microphone)[1];
        assert_eq!(no.description(Language::Fr), no.detail);
    }

    #[test]
    fn a_refusal_is_about_the_default_shortcut_only_when_it_names_it() {
        let taken = |keys: &str| Localized::new("hotkeys_taken").with("keys", keys);
        for (refused, expected) in [
            (taken("Alt+F10"), true),
            (taken("Ctrl+F9, Alt+F10"), true),
            (taken("Alt+F9"), false),
            (taken("Ctrl+Alt+F10"), false),
            (Localized::new("settings_not_saved"), false),
        ] {
            assert_eq!(default_keys_taken(&refused), expected, "{refused:?}");
        }
    }

    #[test]
    fn the_default_shortcut_is_one_that_may_be_registered() {
        let keys = crate::hotkeys::parse(DEFAULT_SAVE_KEYS).expect("valid");
        assert_eq!(crate::hotkeys::canonical(&keys), DEFAULT_SAVE_KEYS);
        let default = crate::hotkeys::Hotkeys::default();
        assert_eq!(default.save_replay.as_deref(), Some(DEFAULT_SAVE_KEYS));
    }
}

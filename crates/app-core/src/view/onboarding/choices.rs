use palaclips_engine::EngineConfig;
use palaclips_engine::config::ReplayStorage;
use palaclips_engine::encode::Size;
use palaclips_engine::engine::{ReplayEstimate, estimate_replay_of};
use palaclips_engine::sources::AudioDevice;

use super::Question;
use crate::i18n::{Language, phrase, text};
use crate::settings::DiscordPlan;
use crate::view::audio::{is_unplugged, microphone_choice};
use crate::view::compress::target;
use crate::view::drafts::CompressOptions;
use crate::view::format::{UNKNOWN, bytes, two_sentences};
use crate::view::last_list::LastList;
use crate::view::settings::general::{DISCORD_PLANS, discord_key};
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
    Discord(DiscordPlan),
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
            Self::KeepFolder
            | Self::PickFolder
            | Self::Discord(_)
            | Self::DefaultKeys
            | Self::OtherKeys => return None,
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
        two_sentences(language, &badge, &self.detail)
    }
}

// The keyboard enters a question by its recommended answer, or by the one to change.
pub fn first_stop(choices: &[Choice], given: Option<usize>) -> usize {
    let recommended = || choices.iter().position(|choice| choice.recommended);
    given.or_else(recommended).unwrap_or_default()
}

// The arrows go round the cards.
pub fn neighbour(cards: usize, from: usize, step: Step) -> usize {
    let by = match step {
        Step::Right | Step::Down => 1,
        Step::Left | Step::Up => cards.saturating_sub(1),
    };
    (from + by) % cards.max(1)
}

// A single microphone needs no list, unless the chosen one is another.
fn lists_microphones(config: &EngineConfig, inputs: &LastList<AudioDevice>) -> bool {
    inputs.items().len() > 1 || is_unplugged(&config.audio, inputs)
}

// The answers that ask for a detail before the next question.
pub fn asks_more(answer: Answer, config: &EngineConfig, inputs: &LastList<AudioDevice>) -> bool {
    match answer {
        Answer::Microphone(records) => records && lists_microphones(config, inputs),
        answer => answer == Answer::OtherKeys,
    }
}

pub fn microphone_name(
    language: Language,
    config: &EngineConfig,
    inputs: &LastList<AudioDevice>,
) -> String {
    let (chosen, devices) = (microphone_choice(&config.audio), inputs.items());
    // The engine records the chosen one alone: another name would promise a voice.
    if is_unplugged(&config.audio, inputs) {
        return text(language, "settings.audio.missingDevice");
    }
    // The list could not be read: the chosen one has no name to give.
    if !inputs.is_known() && !chosen.is_empty() {
        return UNKNOWN.to_owned();
    }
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
    pub discord: DiscordPlan,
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

    fn discord_plans(&self) -> Vec<Choice> {
        let of = |plan| {
            let size = target(
                self.language,
                CompressOptions::for_discord(plan).target_bytes(),
            );
            let label = match plan {
                DiscordPlan::Free => "onboarding.discord.no",
                plan => discord_key(plan),
            };
            Choice {
                answer: Answer::Discord(plan),
                label: text(self.language, label),
                detail: phrase(
                    self.language,
                    "onboarding.discord.detail",
                    &[("size", size.into())],
                ),
                recommended: false,
            }
        };
        DISCORD_PLANS.into_iter().map(of).collect()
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

    // The answer in place, for a question asked again. The keys are the ones that work.
    pub fn given(&self, choices: &[Choice], keys: Option<&str>) -> Option<usize> {
        let (audio, replay) = (&self.config.audio, &self.config.replay);
        choices.iter().position(|choice| match choice.answer {
            Answer::Microphone(records) => audio.record_microphone == records,
            Answer::Voice(mixed) => audio.microphone_in_full_mix == mixed,
            Answer::WholeDesktop(mixed) => audio.desktop_in_full_mix == mixed,
            Answer::Duration(seconds) => replay.duration_secs == seconds,
            Answer::Storage(storage) => replay.storage == storage,
            Answer::KeepFolder => !self.folder_refused,
            Answer::PickFolder => false,
            Answer::Discord(plan) => self.discord == plan,
            Answer::DefaultKeys => keys == Some(DEFAULT_SAVE_KEYS),
            Answer::OtherKeys => keys.is_some_and(|keys| keys != DEFAULT_SAVE_KEYS),
        })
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
            Question::Discord => self.discord_plans(),
            Question::Hotkey => self.shortcuts(),
        }
    }
}

#[cfg(test)]
mod tests;

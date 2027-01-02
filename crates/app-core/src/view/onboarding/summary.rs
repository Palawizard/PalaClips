use palaclips_engine::EngineConfig;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::{CaptureTarget, ReplayStorage};

use super::choices::{Facts, microphone_name};
use super::{Question, questions};
use crate::i18n::{Language, phrase, text};
use crate::view::audio::nothing_to_record;
use crate::view::capture::{CardKind, CardState, board};
use crate::view::format::read_together;
use crate::view::games::app_name;
use crate::view::settings::general::discord_key;
use crate::view::settings::hotkeys::Shortcut;
use crate::view::settings::quality::duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryRow {
    pub question: Question,
    pub label: String,
    pub value: String,
    // Only for a shortcut, which is drawn key by key.
    pub keys: Vec<String>,
    // The answer is kept, but does not work.
    pub trouble: bool,
    pub edit_label: String,
}

impl SummaryRow {
    pub fn said(&self, language: Language) -> String {
        let value = match self.keys.as_slice() {
            [] => self.value.clone(),
            keys => keys.join("+"),
        };
        read_together(language, &[&self.label, &value])
    }
}

pub fn screen_name(language: Language, config: &EngineConfig, targets: &[TargetInfo]) -> String {
    let board = board(targets, config, None, language);
    let selected = board.selected.as_deref().and_then(|key| board.card(key));
    match &config.capture {
        CaptureTarget::Window { exe_name, .. } => {
            app_name(&config.storage.game_names, exe_name).to_owned()
        }
        CaptureTarget::PrimaryMonitor => selected.map_or_else(
            || text(language, "onboarding.summary.primary"),
            |card| {
                let named = [("name", card.name.as_str().into())];
                phrase(language, "onboarding.summary.primaryNamed", &named)
            },
        ),
        CaptureTarget::Monitor { device_name, .. } => {
            let found = selected.filter(|card| card.state != CardState::Closed);
            found.map_or_else(|| device_name.clone(), |card| card.name.clone())
        }
    }
}

// A window is captured once it opens, a screen has to be there.
fn is_absent(language: Language, config: &EngineConfig, targets: &[TargetInfo]) -> bool {
    let board = board(targets, config, None, language);
    let selected = board.selected.as_deref().and_then(|key| board.card(key));
    let absent =
        selected.filter(|card| card.kind == CardKind::Monitor && card.state == CardState::Closed);
    !targets.is_empty() && absent.is_some()
}

// Why an answer does not work, said in its place.
fn trouble(
    facts: &Facts<'_>,
    targets: &[TargetInfo],
    shortcut: &Shortcut,
    question: Question,
) -> Option<String> {
    let (language, config) = (facts.language, facts.config);
    match question {
        Question::Screen => is_absent(language, config, targets)
            .then(|| text(language, "onboarding.summary.screenAbsent")),
        Question::Microphone => (config.audio.record_microphone
            && nothing_to_record(&config.audio, facts.inputs))
        .then(|| microphone_name(language, config, facts.inputs)),
        Question::Folder => facts.folder_refused.then(|| {
            let named = [("path", facts.clips_dir.into())];
            phrase(language, "onboarding.summary.folderRefused", &named)
        }),
        Question::Hotkey => (shortcut.taken && !shortcut.keys.is_empty()).then(|| {
            let named = [("keys", shortcut.text().into())];
            phrase(language, "onboarding.hotkey.taken", &named)
        }),
        _ => None,
    }
}

pub fn rows(facts: &Facts<'_>, targets: &[TargetInfo], shortcut: &Shortcut) -> Vec<SummaryRow> {
    let (language, config, keys) = (facts.language, facts.config, &shortcut.keys);
    let (audio, replay) = (&config.audio, &config.replay);
    let words = |key| text(language, key);
    let yes_no = |yes| {
        words(if yes {
            "onboarding.summary.yes"
        } else {
            "onboarding.summary.no"
        })
    };
    let row = |question| {
        let (label, value) = match question {
            Question::Screen => (
                "onboarding.summary.screen",
                screen_name(language, config, targets),
            ),
            Question::Microphone if audio.record_microphone => (
                "onboarding.summary.mic",
                microphone_name(language, config, facts.inputs),
            ),
            Question::Microphone => ("onboarding.summary.mic", yes_no(false)),
            Question::Voice => (
                "onboarding.summary.voice",
                yes_no(audio.microphone_in_full_mix),
            ),
            Question::Mix if audio.desktop_in_full_mix => {
                ("onboarding.summary.mix", words("onboarding.mix.desktop"))
            }
            Question::Mix => ("onboarding.summary.mix", words("onboarding.mix.chosen")),
            Question::Duration => (
                "onboarding.summary.duration",
                duration(language, replay.duration_secs),
            ),
            Question::Storage => (
                "onboarding.summary.storage",
                words(match replay.storage {
                    ReplayStorage::Ram => "onboarding.storage.ram",
                    ReplayStorage::Disk => "onboarding.storage.disk",
                }),
            ),
            Question::Folder => ("onboarding.summary.folder", facts.clips_dir.to_owned()),
            Question::Discord => (
                "onboarding.summary.discord",
                words(discord_key(facts.discord)),
            ),
            Question::Hotkey if keys.is_empty() => {
                ("onboarding.summary.hotkey", words("settings.hotkeys.none"))
            }
            Question::Hotkey => ("onboarding.summary.hotkey", shortcut.text()),
        };
        let label = phrase(language, label, &[("name", audio.full_mix_title().into())]);
        let edited = [("name", label.as_str().into())];
        let trouble = trouble(facts, targets, shortcut, question);
        SummaryRow {
            question,
            edit_label: phrase(language, "onboarding.summary.editLabel", &edited),
            keys: match question {
                Question::Hotkey if trouble.is_none() => keys.clone(),
                _ => Vec::new(),
            },
            trouble: trouble.is_some(),
            label,
            value: trouble.unwrap_or(value),
        }
    };
    questions(config).into_iter().map(row).collect()
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::Localized;
    use palaclips_engine::sources::AudioDevice;

    use super::*;
    use crate::settings::DiscordPlan;
    use crate::view::last_list::LastList;

    fn monitor(name: &str, device: &str, primary: bool) -> TargetInfo {
        TargetInfo::Monitor {
            device_name: device.into(),
            monitor_path: None,
            name: name.into(),
            width: 2560,
            height: 1440,
            refresh_rate: 240,
            primary,
        }
    }

    static UNREAD: LastList<AudioDevice> = LastList::unread();

    fn facts(config: &EngineConfig) -> Facts<'_> {
        Facts {
            language: Language::Fr,
            config,
            clips_dir: r"D:\Clips",
            inputs: &UNREAD,
            estimate: None,
            folder_refused: false,
            discord: DiscordPlan::NitroBasic,
        }
    }

    fn shown(config: &EngineConfig, keys: &[String], taken: bool) -> Vec<SummaryRow> {
        let facts = facts(config);
        let targets = [monitor("Milieu", "A", true), monitor("Droite", "B", false)];
        let keys = keys.to_vec();
        rows(&facts, &targets, &Shortcut { keys, taken })
    }

    fn value(rows: &[SummaryRow], question: Question) -> &str {
        let row = rows.iter().find(|row| row.question == question);
        &row.expect("row").value
    }

    #[test]
    fn every_answer_is_told_with_a_way_to_change_it() {
        let mut config = EngineConfig::default();
        config.audio.record_microphone = true;
        config.audio.microphone_in_full_mix = false;
        config.audio.desktop_in_full_mix = true;
        config.replay.duration_secs = 300;
        config.replay.storage = ReplayStorage::Disk;
        let rows = shown(&config, &["Alt".into(), "F10".into()], false);
        let asked: Vec<Question> = rows.iter().map(|row| row.question).collect();
        assert_eq!(asked, questions(&config));
        for (question, expected) in [
            (Question::Screen, "Écran principal (Milieu)"),
            (Question::Voice, "Non"),
            (Question::Mix, "Tout le son du PC"),
            (Question::Duration, "5 min"),
            (Question::Storage, "Sur le disque"),
            (Question::Folder, r"D:\Clips"),
            (Question::Discord, "Nitro Basic"),
            (Question::Hotkey, "Alt+F10"),
        ] {
            assert_eq!(value(&rows, question), expected);
        }
        for row in &rows {
            assert_eq!(row.edit_label, format!("Modifier : {}", row.label));
            assert!(!row.label.contains('{'), "{row:?}");
            let shortcut = row.question == Question::Hotkey;
            assert_eq!(row.keys.is_empty(), !shortcut, "{row:?}");
            assert!(!row.trouble, "{row:?}");
        }
    }

    #[test]
    fn a_microphone_left_out_and_a_missing_shortcut_are_said() {
        let mut config = EngineConfig::default();
        config.audio.record_microphone = false;
        let rows = shown(&config, &[], false);
        assert!(rows.iter().all(|row| row.question != Question::Voice));
        assert_eq!(value(&rows, Question::Microphone), "Non");
        let none = text(Language::Fr, "settings.hotkeys.none");
        assert_eq!(value(&rows, Question::Hotkey), none);
    }

    #[test]
    fn a_chosen_microphone_that_is_unplugged_is_a_trouble_only_while_it_is_recorded() {
        let mut config = EngineConfig::default();
        config.audio.microphone_device_id = Some("gone".into());
        let mut inputs = LastList::unread();
        inputs.answered(Ok(Vec::new()));
        for records in [true, false] {
            config.audio.record_microphone = records;
            let facts = Facts {
                inputs: &inputs,
                ..facts(&config)
            };
            let rows = rows(&facts, &[], &Shortcut::default());
            let troubled: Vec<Question> = rows
                .iter()
                .filter(|row| row.trouble)
                .map(|row| row.question)
                .collect();
            let expected = if records {
                &[Question::Microphone][..]
            } else {
                &[]
            };
            assert_eq!(troubled, expected);
        }
    }

    fn troubled(rows: &[SummaryRow]) -> Vec<(Question, &str)> {
        let troubled = rows.iter().filter(|row| row.trouble);
        troubled.map(|row| (row.question, &*row.value)).collect()
    }

    #[test]
    fn a_microphone_that_is_asked_for_where_there_is_none_is_a_trouble() {
        let mut config = EngineConfig::default();
        config.audio.record_microphone = true;
        let mut inputs = LastList::unread();
        inputs.answered(Err(Localized::new("internal_error")));
        let told = |inputs: &LastList<AudioDevice>| {
            let facts = Facts {
                inputs,
                ..facts(&config)
            };
            rows(&facts, &[], &Shortcut::default())
        };
        assert_eq!(troubled(&told(&inputs)), [], "nobody knows");
        inputs.answered(Ok(Vec::new()));
        let none = (Question::Microphone, "Aucun micro trouvé");
        assert_eq!(troubled(&told(&inputs)), [none]);
    }

    #[test]
    fn a_screen_that_is_not_there_and_a_folder_that_refuses_are_troubles() {
        let mut config = EngineConfig {
            capture: CaptureTarget::Monitor {
                device_name: "C".into(),
                monitor_path: None,
            },
            ..EngineConfig::default()
        };
        let absent = (Question::Screen, "L'écran choisi n'est pas branché.");
        let keys = ["F8".to_owned()];
        assert_eq!(troubled(&shown(&config, &keys, false)), [absent]);
        let shortcut = Shortcut {
            keys: keys.to_vec(),
            taken: false,
        };
        let refused = Facts {
            folder_refused: true,
            ..facts(&config)
        };
        let unlisted = rows(&refused, &[], &shortcut);
        let folder = r"D:\Clips : PalaClips ne peut pas y écrire.";
        assert_eq!(troubled(&unlisted), [(Question::Folder, folder)]);

        config.capture = CaptureTarget::Window {
            exe_name: "game.exe".into(),
            title_hint: None,
        };
        assert_eq!(troubled(&shown(&config, &keys, false)), [], "not open yet");
    }

    #[test]
    fn a_shortcut_that_another_app_has_is_not_shown_as_if_it_worked() {
        let rows = shown(
            &EngineConfig::default(),
            &["Alt".into(), "F10".into()],
            true,
        );
        let last = rows.last().expect("shortcut");
        assert!(last.trouble && last.keys.is_empty());
        assert!(last.value.starts_with("Alt+F10 est déjà pris"), "{last:?}");
        assert!(last.said(Language::Fr).contains(&last.value));
    }

    #[test]
    fn the_captured_screen_is_named_even_when_it_is_not_there() {
        let mut config = EngineConfig::default();
        let targets = [monitor("Milieu", "A", true), monitor("Droite", "B", false)];
        let name = |config: &EngineConfig, targets| screen_name(Language::Fr, config, targets);
        assert_eq!(name(&config, &[]), "Écran principal");
        let screen = |device: &str| CaptureTarget::Monitor {
            device_name: device.into(),
            monitor_path: None,
        };
        config.capture = screen("B");
        assert_eq!(name(&config, &targets), "Droite");
        config.capture = screen("C");
        assert_eq!(name(&config, &targets), "C");
        config.capture = CaptureTarget::Window {
            exe_name: "game.exe".into(),
            title_hint: None,
        };
        assert!(name(&config, &targets).to_lowercase().starts_with("game"));
    }
}

use palaclips_engine::events::Localized;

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
        discord: DiscordPlan::Free,
    }
}

fn advised(choices: &[Choice]) -> Answer {
    let advised: Vec<&Choice> = choices.iter().filter(|c| c.recommended).collect();
    assert_eq!(advised.len(), 1, "{choices:?}");
    assert_eq!(&choices[first_stop(choices, None)], advised[0]);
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
fn a_question_asked_again_starts_from_the_answer_in_place() {
    let mut config = EngineConfig::default();
    config.audio.record_microphone = false;
    config.audio.microphone_in_full_mix = false;
    config.audio.desktop_in_full_mix = true;
    config.replay.duration_secs = 300;
    config.replay.storage = ReplayStorage::Ram;
    let mut facts = facts(&config, None);
    let given = |facts: &Facts<'_>, question, keys| {
        let choices = facts.choices(question);
        let given = facts.given(&choices, keys);
        if let Some(given) = given {
            assert_eq!(first_stop(&choices, Some(given)), given);
        }
        given.map(|given| choices[given].answer)
    };
    for (question, expected) in [
        (Question::Microphone, Answer::Microphone(false)),
        (Question::Voice, Answer::Voice(false)),
        (Question::Mix, Answer::WholeDesktop(true)),
        (Question::Duration, Answer::Duration(300)),
        (Question::Storage, MEMORY),
        (Question::Folder, Answer::KeepFolder),
    ] {
        assert_eq!(given(&facts, question, None), Some(expected));
    }
    let of_keys = |keys| given(&facts, Question::Hotkey, keys);
    assert_eq!(of_keys(Some("Alt+F10")), Some(Answer::DefaultKeys));
    assert_eq!(of_keys(Some("F8")), Some(Answer::OtherKeys));
    assert_eq!(of_keys(None), None, "none, or one that does not work");
    facts.folder_refused = true;
    assert_eq!(given(&facts, Question::Folder, None), None);
}

#[test]
fn every_question_about_recording_recommends_a_single_answer() {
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
fn each_discord_plan_is_offered_with_its_size_and_none_is_advised() {
    let config = EngineConfig::default();
    let facts = Facts {
        discord: DiscordPlan::NitroBasic,
        ..facts(&config, None)
    };
    let choices = facts.choices(Question::Discord);
    let said = choices
        .iter()
        .map(|choice| (choice.answer, &*choice.label, &*choice.detail));
    let expected = [
        (DiscordPlan::Free, "Non", "20 Mo au plus par clip"),
        (
            DiscordPlan::NitroBasic,
            "Nitro Basic",
            "50 Mo au plus par clip",
        ),
        (DiscordPlan::Nitro, "Nitro", "1 Go au plus par clip"),
    ]
    .map(|(plan, label, detail)| (Answer::Discord(plan), label, detail));
    assert_eq!(said.collect::<Vec<_>>(), expected);
    assert!(choices.iter().all(|choice| !choice.recommended));
    assert_eq!(facts.given(&choices, None), Some(1));
    assert_eq!(first_stop(&choices, None), 0);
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
    let read = |config: &EngineConfig| serde_json::to_value(config).expect("json");
    let before = read(&config);
    for (answer, field) in [
        (Answer::Microphone(false), "/audio/record_microphone"),
        (Answer::Voice(false), "/audio/microphone_in_full_mix"),
        (Answer::WholeDesktop(true), "/audio/desktop_in_full_mix"),
        (Answer::Duration(30), "/replay/duration_secs"),
        (DISK, "/replay/storage"),
    ] {
        let mut after = read(&answer.over(&config).expect("kept with the settings"));
        let was = before.pointer(field).expect("a field").clone();
        let changed = after.pointer_mut(field).expect("a field");
        assert_ne!(std::mem::replace(changed, was.clone()), was, "{answer:?}");
        assert_eq!(after, before, "{answer:?}");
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
    let empty = listed(Vec::new());
    let name = |config: &EngineConfig, inputs| microphone_name(Language::En, config, inputs);
    assert_eq!(name(&config, &inputs), "Webcam");
    config.audio.microphone_device_id = Some("a".into());
    assert_eq!(name(&config, &inputs), "Casque");
    config.audio.microphone_device_id = Some("unplugged".into());
    let missing = text(Language::En, "settings.audio.missingDevice");
    assert_eq!(name(&config, &inputs), missing);
    assert_eq!(name(&config, &empty), missing);
    let default = text(Language::En, "settings.audio.defaultDevice");
    let mut unread = LastList::default();
    unread.answered(Err(Localized::new("internal_error")));
    assert_eq!(name(&config, &unread), UNKNOWN, "nothing is said missing");
    config.audio.microphone_device_id = None;
    assert_eq!(name(&config, &unread), default);
    let none = text(Language::En, "onboarding.mic.none");
    assert_eq!(name(&config, &empty), none);
    let facts = Facts {
        inputs: &inputs,
        ..facts(&config, None)
    };
    let yes = &facts.choices(Question::Microphone)[0];
    assert!(yes.detail.contains("Webcam"));
    let said = yes.description(Language::Fr);
    assert_eq!(said, format!("Conseillé. {}", yes.detail));
    let chinese = yes.description(Language::ZhCn);
    assert!(chinese.ends_with(&format!("。{}", yes.detail)), "{chinese}");
    let no = &facts.choices(Question::Microphone)[1];
    assert_eq!(no.description(Language::Fr), no.detail);
}

#[test]
fn a_single_microphone_is_listed_only_when_another_one_was_chosen() {
    let mut config = EngineConfig::default();
    let mut inputs = LastList::default();
    inputs.answered(Ok(vec![device("a", "Casque", true)]));
    assert!(!lists_microphones(&config, &inputs));
    config.audio.microphone_device_id = Some("a".into());
    assert!(!lists_microphones(&config, &inputs));
    config.audio.microphone_device_id = Some("unplugged".into());
    assert!(lists_microphones(&config, &inputs));
    assert!(!lists_microphones(&config, &UNREAD), "not known yet");
    let webcam = device("b", "Webcam", false);
    inputs.answered(Ok(vec![device("a", "Casque", true), webcam]));
    config.audio.microphone_device_id = None;
    assert!(lists_microphones(&config, &inputs));
}

#[test]
fn only_a_microphone_to_choose_and_another_shortcut_ask_for_more() {
    let config = EngineConfig::default();
    let mut inputs = LastList::default();
    inputs.answered(Ok(vec![device("a", "Casque", true)]));
    let yes = Answer::Microphone(true);
    assert!(!asks_more(yes, &config, &inputs), "nothing to choose");
    let webcam = device("b", "Webcam", false);
    inputs.answered(Ok(vec![device("a", "Casque", true), webcam]));
    for answer in [yes, Answer::OtherKeys] {
        assert!(asks_more(answer, &config, &inputs), "{answer:?}");
    }
    for answer in [
        Answer::Microphone(false),
        Answer::DefaultKeys,
        Answer::PickFolder,
        MEMORY,
    ] {
        assert!(!asks_more(answer, &config, &inputs), "{answer:?}");
    }
}

#[test]
fn the_default_shortcut_is_one_that_may_be_registered() {
    let keys = crate::hotkeys::parse(DEFAULT_SAVE_KEYS).expect("valid");
    assert_eq!(crate::hotkeys::canonical(&keys), DEFAULT_SAVE_KEYS);
    let default = crate::hotkeys::Hotkeys::default();
    assert_eq!(default.save_replay.as_deref(), Some(DEFAULT_SAVE_KEYS));
}

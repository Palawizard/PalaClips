use palaclips_engine::config::AUDIO_KBPS;
use palaclips_engine::encode::Size;
use palaclips_engine::engine::estimate_replay_of;

use super::*;
use crate::i18n::Language;
use crate::view::settings::quality::follow_the_replay;

fn asked(config: &EngineConfig, source: Option<Size>, tab: QualityTab) -> Questions {
    let facts = |facts: &Facts<'_>| facts.questions(tab);
    known(config, source, facts)
}

fn known<T>(config: &EngineConfig, source: Option<Size>, read: impl Fn(&Facts<'_>) -> T) -> T {
    let replay = source.map(|source| estimate_replay_of(config, source));
    let recording = source.map(|source| estimate_replay_of(&config.for_recording(), source));
    let facts = Facts {
        language: Language::Fr,
        config,
        replay: replay.as_ref(),
        recording: recording.as_ref(),
        encoders: &Encoders::default(),
        free_memory: None,
    };
    read(&facts)
}

fn all(questions: Questions) -> Vec<Question> {
    let Questions {
        easy,
        advanced,
        shared,
    } = questions;
    easy.into_iter().chain(advanced).chain(shared).collect()
}

fn screen(height: u32) -> Option<Size> {
    Some(Size::new(height * 16 / 9, height))
}

fn question(config: &EngineConfig, tab: QualityTab, label: &str) -> Question {
    let mut questions = all(asked(config, screen(1440), tab)).into_iter();
    let found = questions.find(|question| question.label == label);
    found.unwrap_or_else(|| panic!("no question named {label}"))
}

fn texts(question: &Question) -> Vec<&str> {
    let offers = question.offers.iter();
    offers.map(|offer| offer.text.as_str()).collect()
}

fn chosen(question: &Question) -> &str {
    let mut offers = question.offers.iter();
    let chosen = offers.find(|offer| offer.value == question.chosen);
    chosen.map_or("", |offer| &offer.text)
}

fn after(config: &EngineConfig, answer: Answer, tab: QualityTab) -> EngineConfig {
    let mut config = config.clone();
    answer.apply(&mut config, &mut Encoders::default(), tab, 1440);
    config
}

fn with_a_recording_of_its_own() -> EngineConfig {
    let mut config = EngineConfig::default();
    follow_the_replay(&mut config, false);
    config
}

fn labels(questions: &[Question]) -> Vec<&str> {
    let labels = questions.iter().map(|question| question.label.as_str());
    labels.collect()
}

const SHARED: [&str; 4] = [
    "Écart entre points de coupe",
    "Quand le GPU est à fond",
    "Codec audio",
    "Débit audio",
];

#[test]
fn each_tab_shows_what_everyone_sets_and_folds_the_rest() {
    let of_the_video = ["Qualité", "Images par seconde", "Résolution de sortie"];
    let follows = EngineConfig::default();
    let replay = asked(&follows, screen(1440), QualityTab::Replay);
    assert_eq!(labels(&replay.easy)[0], "Durée du replay");
    assert_eq!(labels(&replay.easy)[1..], of_the_video);
    let expected = ["Après l'appui", "Replay gardé"];
    assert_eq!(labels(&replay.advanced), expected);
    assert_eq!(labels(&replay.shared), SHARED);
    let recording = asked(&follows, screen(1440), QualityTab::Recording);
    assert!(recording.easy.is_empty() && recording.advanced.is_empty());
    assert_eq!(labels(&recording.shared), SHARED);
    let own = with_a_recording_of_its_own();
    let recording = asked(&own, screen(1440), QualityTab::Recording);
    assert_eq!(labels(&recording.easy), of_the_video);
    assert!(recording.advanced.is_empty());
    for (config, expected) in [
        (&follows, &["Encodeur", "Codec"][..]),
        (
            &own,
            &["Encodeur", "Codec du replay", "Codec de l'enregistrement"][..],
        ),
    ] {
        let hardware = known(config, screen(1440), |facts| facts.hardware_questions());
        assert_eq!(labels(&hardware.easy), expected);
        assert!(hardware.easy[0].restarts);
        assert!(hardware.easy[1].restarts);
    }
}

#[test]
fn only_the_settings_that_restart_the_replay_are_marked() {
    let marked = |config: &EngineConfig, tab| {
        let questions = all(asked(config, screen(1440), tab)).into_iter();
        let marked = questions.filter(|question| question.restarts);
        marked.map(|question| question.label).collect::<Vec<_>>()
    };
    let mut config = with_a_recording_of_its_own();
    config.replay.storage = ReplayStorage::Disk;
    config.video.encoder = EncoderChoice::Cpu;
    for config in [with_a_recording_of_its_own(), config] {
        let of_the_replay = [
            "Qualité",
            "Images par seconde",
            "Résolution de sortie",
            "Replay gardé",
        ];
        let replay = marked(&config, QualityTab::Replay);
        assert_eq!(replay[..4], of_the_replay);
        assert_eq!(replay[4..], SHARED);
        assert_eq!(marked(&config, QualityTab::Recording), SHARED);
    }
}

#[test]
fn the_folded_settings_name_those_that_were_changed() {
    let told = |config: &EngineConfig, tab| {
        known(config, screen(1440), |facts| facts.changed_when_folded(tab))
    };
    let mut config = with_a_recording_of_its_own();
    config.replay.duration_secs = 300;
    config.video.fps = 30;
    for tab in QualityTab::ALL {
        assert_eq!(told(&config, tab), None, "nothing folded has changed");
    }
    config.replay.after_secs = 30;
    config.audio.bitrate_kbps = 320;
    let replay = told(&config, QualityTab::Replay);
    let expected = "Modifiés : Après l'appui, Débit audio";
    assert_eq!(replay.as_deref(), Some(expected));
    let recording = told(&config, QualityTab::Recording);
    assert_eq!(recording.as_deref(), Some("Modifiés : Débit audio"));
}

#[test]
fn each_folded_setting_is_named_in_the_tabs_that_have_it() {
    type Change = fn(&mut EngineConfig);
    let both = &QualityTab::ALL[..];
    let replay = &[QualityTab::Replay][..];
    let changes: [(Change, &str, &[QualityTab]); 6] = [
        (
            |config| config.replay.after_secs = 30,
            "Après l'appui",
            replay,
        ),
        (
            |config| config.replay.storage = ReplayStorage::Disk,
            "Replay gardé",
            replay,
        ),
        (
            |config| config.video.keyframe_interval_secs = 4.0,
            "Écart entre points de coupe",
            both,
        ),
        (
            |config| config.video.gpu_priority = GpuPriority::Capture,
            "Quand le GPU est à fond",
            both,
        ),
        (
            |config| config.audio.codec = AudioCodec::Opus,
            "Codec audio",
            both,
        ),
        (
            |config| config.audio.bitrate_kbps = 320,
            "Débit audio",
            both,
        ),
    ];
    for (change, name, tabs) in changes {
        let mut config = with_a_recording_of_its_own();
        change(&mut config);
        for tab in QualityTab::ALL {
            let told = known(&config, screen(1440), |facts| {
                facts.changed_when_folded(tab)
            });
            let expected = tabs.contains(&tab).then(|| format!("Modifiés : {name}"));
            assert_eq!(told, expected, "{name} {tab:?}");
        }
    }
}

#[test]
fn the_folder_of_a_replay_back_in_memory_is_not_told_as_changed() {
    let mut config = with_a_recording_of_its_own();
    config.replay.disk_dir = Some("D:\\Replay".into());
    let told = known(&config, screen(1440), |facts| {
        facts.changed_when_folded(QualityTab::Replay)
    });
    assert_eq!(told, None);
}

#[test]
fn the_mark_is_explained_before_the_first_setting_that_has_it() {
    let config = with_a_recording_of_its_own();
    let on_top = |tab| {
        known(&config, screen(1440), |facts| {
            facts.questions(tab).the_first_ones_restart()
        })
    };
    assert!(on_top(QualityTab::Replay));
    assert!(!on_top(QualityTab::Recording));
}

#[test]
fn every_answer_that_is_offered_is_accepted_and_becomes_the_chosen_one() {
    let config = with_a_recording_of_its_own();
    for source in [200, 360, 720, 1080, 1440, 2160].map(screen) {
        for tab in QualityTab::ALL {
            for (place, question) in all(asked(&config, source, tab)).iter().enumerate() {
                for offer in &question.offers {
                    let answered = after(&config, offer.value, tab);
                    assert!(answered.validate().is_ok(), "{offer:?}");
                    let again = &all(asked(&answered, source, tab))[place];
                    assert_eq!(chosen(again), offer.text, "{source:?}");
                }
            }
        }
    }
    assert!(SOUND_RATES.iter().all(|kbps| AUDIO_KBPS.contains(kbps)));
}

#[test]
fn a_number_that_is_typed_is_accepted_from_one_end_to_the_other() {
    let mut config = with_a_recording_of_its_own();
    for tab in QualityTab::ALL {
        for answer in [
            Answer::Quality(VideoQuality::Custom),
            Answer::Rate(75),
            Answer::height(900),
        ] {
            config = after(&config, answer, tab);
        }
    }
    config.replay.after_secs = 45;
    for source in [None, screen(200), screen(1080), screen(5000)] {
        for tab in QualityTab::ALL {
            let questions = all(asked(&config, source, tab));
            let amounts: Vec<&Amount> = questions
                .iter()
                .filter_map(|question| question.amount.as_ref())
                .collect();
            assert_eq!(amounts.len(), if tab == QualityTab::Replay { 4 } else { 3 });
            for amount in amounts {
                for value in [*amount.range.start(), *amount.range.end()] {
                    let typed = after(&config, (amount.answer)(value), tab);
                    assert!(typed.validate().is_ok(), "{} {value}", amount.label);
                }
            }
        }
    }
}

#[test]
fn a_value_outside_the_list_takes_its_place_in_it() {
    let mut config = EngineConfig::default();
    config.replay.duration_secs = 75;
    config.video.keyframe_interval_secs = 0.25;
    config.audio.bitrate_kbps = 100;
    let length = question(&config, QualityTab::Replay, "Durée du replay");
    assert_eq!(chosen(&length), "1 min 15 s");
    assert_eq!(texts(&length)[5..8], ["1 min", "1 min 15 s", "1 min 30 s"]);
    let interval = question(&config, QualityTab::Replay, "Écart entre points de coupe");
    assert_eq!(texts(&interval), ["0,25 s", "0,5 s", "1 s", "2 s", "4 s"]);
    let sound = question(&config, QualityTab::Replay, "Débit audio");
    assert_eq!(texts(&sound)[..3], ["64 kb/s", "96 kb/s", "100 kb/s"]);
}

#[test]
fn choosing_the_free_value_again_keeps_the_number_that_was_typed() {
    let config = EngineConfig::default();
    let free = |config: &EngineConfig, label| {
        let question = question(config, QualityTab::Replay, label);
        let offer = question.offers.last().expect("free").clone();
        assert_eq!(offer.text, "Personnalisé");
        (offer.value, question.amount.map(|amount| amount.value))
    };
    for (label, first, typed) in [
        ("Après l'appui", Answer::After(20), Answer::After(45)),
        ("Images par seconde", Answer::Rate(50), Answer::Rate(75)),
        (
            "Résolution de sortie",
            Answer::height(900),
            Answer::height(800),
        ),
    ] {
        assert_eq!(free(&config, label), (first, None));
        let config = after(&config, typed, QualityTab::Replay);
        let (again, amount) = free(&config, label);
        assert_eq!(again, typed);
        assert!(amount.is_some());
    }
}

#[test]
fn only_the_heights_below_the_source_and_the_chosen_one_are_offered() {
    let offered = |config: &EngineConfig| {
        let questions = asked(config, screen(1080), QualityTab::Replay).easy;
        let resolution = questions.last().expect("resolution");
        texts(resolution).join(", ")
    };
    let native = EngineConfig::default();
    assert_eq!(offered(&native), "Native, 720p, Personnalisé");
    let taller = after(&native, Answer::height(1440), QualityTab::Replay);
    assert_eq!(offered(&taller), "Native, 720p, 1440p, Personnalisé");
}

#[test]
fn a_question_about_the_recordings_says_it_to_a_screen_reader() {
    let config = after(
        &with_a_recording_of_its_own(),
        Answer::Rate(75),
        QualityTab::Recording,
    );
    let rate = question(&config, QualityTab::Recording, "Images par seconde");
    assert_eq!(rate.name, "Images par seconde (enregistrement)");
    let amount = rate.amount.expect("amount");
    let expected = "Images par seconde, valeur personnalisée (enregistrement)";
    assert_eq!((amount.label.as_str(), amount.value), (expected, 75));
    let rate = question(&config, QualityTab::Replay, "Images par seconde");
    assert_eq!(rate.name, rate.label);
    assert!(rate.amount.is_none());
}

#[test]
fn each_quality_says_the_bitrate_it_gives_at_the_chosen_size() {
    let config = after(
        &with_a_recording_of_its_own(),
        Answer::Rate(30),
        QualityTab::Recording,
    );
    let help = |tab| question(&config, tab, "Qualité").help.text;
    let expected = "Règle le débit de la vidéo. En 2560×1440 à 60 i/s : \
        Haute 66,4 Mb/s, Équilibrée 39,8 Mb/s, Légère 17,7 Mb/s.";
    let spoken = |help: String| help.replace('\u{a0}', " ").replace('\u{2060}', "");
    let replay = help(QualityTab::Replay);
    assert!(replay.contains("66,4\u{a0}Mb/\u{2060}s"), "{replay}");
    assert_eq!(spoken(replay), expected);
    let recording = spoken(help(QualityTab::Recording));
    assert!(recording.contains("30 i/s : Haute 33,2 Mb/s"));
    let unknown = asked(&config, None, QualityTab::Replay);
    assert_eq!(unknown.easy[1].help, Help::default());
}

#[test]
fn a_free_bitrate_is_shown_to_the_nearest_megabit() {
    let mut config = EngineConfig::default();
    config.video.quality = VideoQuality::Custom;
    for (kbps, shown) in [(12_000, 12), (12_499, 12), (12_500, 13)] {
        config.video.bitrate_kbps = kbps;
        let quality = question(&config, QualityTab::Replay, "Qualité");
        assert_eq!(quality.amount.map(|amount| amount.value), Some(shown));
    }
}

#[test]
fn each_video_is_offered_the_codecs_that_go_with_the_other_one() {
    use palaclips_engine::config::{AdapterId, AdapterLocation, CaptureTarget};
    use palaclips_engine::encode::{AdapterInfo, EncoderInfo};
    let card = |bus| AdapterInfo {
        id: AdapterId {
            vendor: 1,
            device: bus,
            subsystem: 0,
            location: AdapterLocation::Pci([bus, 0, 0]),
        },
        name: format!("Card {bus}"),
        is_default: bus == 1,
    };
    let of = |bus, codec| EncoderInfo {
        adapter: Some(card(bus)),
        name: format!("{codec:?}"),
        description: String::new(),
        codec,
        hardware: true,
        failure: None,
    };
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        of(1, VideoCodec::H264),
        of(1, VideoCodec::Hevc),
        of(2, VideoCodec::H264),
        of(2, VideoCodec::Av1),
    ]));
    encoders.set_output(&CaptureTarget::PrimaryMonitor, Some(card(2)));
    let mut config = with_a_recording_of_its_own();
    config.video.codec = VideoCodec::Hevc;
    config.record.video.as_mut().expect("its own").codec = VideoCodec::H264;
    let facts = Facts {
        language: Language::Fr,
        config: &config,
        replay: None,
        recording: None,
        encoders: &encoders,
        free_memory: None,
    };
    let disabled = |tab| -> Vec<String> {
        let offers = facts.codec(tab).offers.into_iter();
        offers.filter(|o| o.disabled).map(|o| o.text).collect()
    };
    assert!(disabled(QualityTab::Replay).is_empty());
    assert_eq!(disabled(QualityTab::Recording), ["AV1"]);
}

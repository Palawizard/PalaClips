use std::collections::BTreeMap;

use palaclips_engine::EngineConfig;
use palaclips_engine::config::{CaptureTarget, SYNC_OFFSET_RANGE_MS};
use palaclips_engine::engine::track_descriptors;
use palaclips_engine::events::Localized;
use palaclips_engine::sources::AppSession;
use proptest::prelude::*;

use super::candidates::{Heard, Open, available, in_shown_order};
use super::state::AudioState;
use super::texts::*;
use super::*;
use crate::settings::default_names;

fn audio(apps: &[&str]) -> AudioSettings {
    let mut audio = AudioSettings {
        default_names: default_names(Language::Fr),
        ..AudioSettings::default()
    };
    for exe in apps {
        audio = with_new_app(&audio, exe, exe.trim_end_matches(".exe"));
    }
    audio
}

fn session(exe: &str, peak: f32) -> AppSession {
    AppSession {
        exe_name: exe.into(),
        app_name: exe.trim_end_matches(".exe").into(),
        process_id: 7,
        peak,
    }
}

#[test]
fn the_tracks_come_in_the_order_of_a_clip_and_only_the_recorded_ones_are_numbered() {
    let mut audio = audio(&["Discord.exe", "Spotify.exe"]);
    audio.record_microphone = false;
    let rows = rows(&audio);
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "mix",
            "microphone",
            "app:discord.exe",
            "app:spotify.exe",
            "game"
        ]
    );
    assert_eq!(numbers(&rows), [Some(0), None, Some(1), Some(2), Some(3)]);
}

#[test]
fn a_track_added_while_the_replay_runs_waits_for_apply_and_has_no_level() {
    let saved = audio(&["Discord.exe"]);
    let draft = with_new_app(&saved, "Spotify.exe", "Spotify");
    let running = running_tracks(&saved, true);
    assert_eq!(meter_index(&running, "game"), Some(3));
    let rows = rows(&draft);
    let waiting: Vec<bool> = rows
        .iter()
        .map(|row| waits_for_apply(row, &running, true))
        .collect();
    assert_eq!(waiting, [false, false, false, true, false]);
    assert!(running_tracks(&saved, false).is_empty());
    assert!(!waits_for_apply(&rows[3], &[], false));
}

#[test]
fn a_name_is_tidied_and_refused_when_another_track_has_it() {
    let rows = rows(&audio(&["Discord.exe"]));
    let choice = |typed: &str| name_choice(&rows, "app:discord.exe", typed);
    assert_eq!(
        choice("  Mes   amis "),
        NameChoice::Rename("Mes amis".into())
    );
    assert_eq!(choice("micro"), NameChoice::Taken("micro".into()));
    assert_eq!(choice("   "), NameChoice::Keep);
    assert_eq!(choice("Discord"), NameChoice::Keep);
}

#[test]
fn a_refused_name_is_forgotten_once_no_other_track_has_it() {
    let mut state = AudioState::default();
    let audio = audio(&["Discord.exe", "Spotify.exe"]);
    let refuse = |state: &mut AudioState| {
        let name = "Discord".to_owned();
        state.refused_names.refuse("app:spotify.exe", name, 0);
    };
    refuse(&mut state);
    state.forget_the_free_names(&rows(&audio));
    assert!(state.refused_names.get("app:spotify.exe").is_some());
    let renamed = renamed(&audio, &rows(&audio)[2], "Amis");
    let without_the_other = without_app(&audio, "Discord.exe");
    let without_the_track = without_app(&audio, "Spotify.exe");
    for changed in [renamed, without_the_other, without_the_track] {
        refuse(&mut state);
        state.forget_the_free_names(&rows(&changed));
        assert!(state.refused_names.get("app:spotify.exe").is_none());
        assert!(state.take_unread_refusal(0).is_none());
    }
}

#[test]
fn a_default_name_typed_again_is_not_kept_as_a_chosen_name() {
    let audio = audio(&["Discord.exe"]);
    let all = rows(&audio);
    let named = renamed(&audio, &all[0], "Tout");
    assert_eq!(named.full_mix_label.as_deref(), Some("Tout"));
    let default = audio.default_names.mix.clone();
    let back = renamed(&named, &rows(&named)[0], &default);
    assert_eq!(back.full_mix_label, None);
    let app = renamed(&audio, &all[2], "Amis");
    assert_eq!(app.app_tracks[0].label, "Amis");
    let late = with_offset(&audio, &all[2], -40);
    assert_eq!(late.app_tracks[0].sync_offset_ms, -40);
    assert_eq!(with_offset(&audio, &all[3], 25).game_sync_offset_ms, 25);
    assert!(!recorded(&audio, TrackKind::Game, false).auto_game_track);
    assert!(without_app(&audio, "Discord.exe").app_tracks.is_empty());
}

#[test]
fn the_cost_of_many_tracks_is_only_said_past_the_calm_count() {
    let exes: Vec<String> = (0..14).map(|index| format!("app{index}.exe")).collect();
    let names: Vec<&str> = exes.iter().map(String::as_str).collect();
    assert_eq!(many_tracks_text(Language::Fr, &audio(&names[..12])), None);
    let said = many_tracks_text(Language::Fr, &audio(&names)).expect("text");
    assert_eq!(
        said,
        "2 pistes d'applis au-delà de 12 ajoutent environ 10 % d'un cœur du processeur, 2,8 Mo de RAM et jusqu'à 2,8 Mo par minute de clip."
    );
}

#[test]
fn the_default_device_is_named_and_an_unplugged_one_is_not_replaced() {
    let devices = [
        AudioDevice {
            id: "a".into(),
            name: "Casque".into(),
            default: true,
        },
        AudioDevice {
            id: "b".into(),
            name: "Écran".into(),
            default: false,
        },
    ];
    let choices = desktop_choices(Language::Fr, &devices);
    let labels: Vec<&str> = choices.iter().map(|choice| choice.text.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Tous les sons sauf PalaClips",
            "Par défaut (Casque)",
            "Casque",
            "Écran"
        ]
    );
    assert_eq!(device_choices(Language::Fr, &[])[0].text, "Par défaut");
    let audio = audio(&[]);
    let offered = |audio| with_the_chosen(Language::Fr, choices.clone(), desktop_choice(audio));
    let index = |audio| {
        let id = desktop_choice(audio);
        offered(audio).iter().position(|choice| choice.value == id)
    };
    assert_eq!(index(&audio), Some(0));
    let on_screen = with_desktop_choice(&audio, "b");
    assert_eq!(index(&on_screen), Some(3));
    let default = with_desktop_choice(&on_screen, "");
    assert_eq!(default.output_device_id, None);
    assert_eq!(index(&default), Some(1));
    let without_palaclips = with_desktop_choice(&default, EXCEPT_PALACLIPS);
    assert_eq!(index(&without_palaclips), Some(0));
    let back = with_desktop_choice(&without_palaclips, "");
    assert_eq!(back, default);
    let gone = with_desktop_choice(&audio, "unplugged");
    assert_eq!(index(&gone), Some(4));
    assert_eq!(offered(&gone)[4].text, "Appareil débranché");
    assert_eq!(offered(&audio), choices);
}

#[test]
fn the_microphones_are_offered_once_they_are_known_with_the_chosen_one() {
    let mut settings = audio(&[]);
    settings.microphone_device_id = Some("gone".into());
    let mut inputs = LastList::default();
    assert!(microphone_offers(Language::Fr, &settings, &inputs).is_empty());
    assert!(!is_unplugged(&settings, &inputs), "not known yet");
    inputs.answered(Ok(vec![AudioDevice {
        id: "webcam".into(),
        name: "Webcam".into(),
        default: false,
    }]));
    let offers = microphone_offers(Language::Fr, &settings, &inputs);
    let offers: Vec<_> = offers.iter().map(|offer| offer.value.as_str()).collect();
    assert_eq!(offers, ["", "webcam", "gone"]);
    assert!(is_unplugged(&settings, &inputs));
    settings.microphone_device_id = None;
    assert_eq!(microphone_offers(Language::Fr, &settings, &inputs).len(), 2);
    assert!(!is_unplugged(&settings, &inputs));
}

#[test]
fn the_applications_heard_a_moment_ago_come_first_and_the_tracked_ones_are_left_out() {
    let sessions = [
        session("Zoom.exe", 0.5),
        session("Brave.exe", 0.0),
        session("Discord.exe", 0.4),
    ];
    let names = BTreeMap::new();
    let open = Open {
        sessions: &sessions,
        windows: &[],
        game_names: &names,
    };
    let mut heard = Heard::default();
    heard.listen(&sessions, 1_000);
    let audio = audio(&["discord.exe"]);
    let order = |query: &str, now| -> Vec<String> {
        let found = available(&open, &audio, query, &heard, now);
        found.into_iter().map(|candidate| candidate.exe).collect()
    };
    assert_eq!(order("", 2_000), ["Zoom.exe", "Brave.exe"]);
    assert_eq!(order("", 20_000), ["Brave.exe", "Zoom.exe"]);
    assert_eq!(order(" BRA ", 2_000), ["Brave.exe"]);
    assert_ne!(
        heard.signature(&sessions, 2_000),
        heard.signature(&sessions, 20_000)
    );
    let fresh = available(&open, &audio, "", &heard, 20_000);
    let shown = ["Zoom.exe".to_owned(), "Brave.exe".to_owned()];
    let kept = in_shown_order(fresh.clone(), &shown, true);
    assert_eq!(kept[0].exe, "Zoom.exe");
    assert_eq!(in_shown_order(fresh, &shown, false)[0].exe, "Brave.exe");
}

#[test]
fn a_track_says_what_it_records() {
    let mut config = EngineConfig {
        audio: audio(&["Discord.exe"]),
        ..EngineConfig::default()
    };
    let all = rows(&config.audio);
    let detail = |config: &EngineConfig, row: &Row, source, open| {
        track_detail(Language::Fr, config, row, source, |_| open)
    };
    assert_eq!(detail(&config, &all[0], None, true), "");
    assert_eq!(detail(&config, &all[2], None, true), "Discord.exe");
    assert_eq!(
        detail(&config, &all[2], None, false),
        "Discord.exe · pas lancée"
    );
    let game = &all[3];
    assert_eq!(
        detail(&config, game, None, true),
        "Suit le jeu au premier plan"
    );
    assert_eq!(
        detail(&config, game, Some("Game-Shipping.exe"), true),
        "Suit : Game-Shipping"
    );
    let names = &mut config.storage.game_names;
    names.insert("game-shipping.exe".into(), "Le jeu".into());
    assert_eq!(
        detail(&config, game, Some("Game-Shipping.exe"), true),
        "Suit : Le jeu"
    );
    config.capture = CaptureTarget::Window {
        exe_name: "Game-Shipping.exe".into(),
        title_hint: None,
    };
    assert_eq!(
        detail(&config, game, None, true),
        "Suit l'appli de la fenêtre capturée"
    );
}

#[test]
fn a_game_track_fixed_on_an_application_names_it_whatever_the_engine_follows() {
    let mut config = EngineConfig {
        audio: with_game_app(&audio(&[]), Some("Game-Shipping.exe")),
        capture: CaptureTarget::Window {
            exe_name: "Discord.exe".into(),
            title_hint: None,
        },
        ..EngineConfig::default()
    };
    let detail = |config: &EngineConfig, open| {
        let game = &rows(&config.audio)[2];
        track_detail(Language::Fr, config, game, Some("Discord.exe"), |exe| {
            assert_eq!(exe, "Game-Shipping.exe");
            open
        })
    };
    assert_eq!(detail(&config, true), "Toujours : Game-Shipping.exe");
    let names = &mut config.storage.game_names;
    names.insert("game-shipping.exe".into(), "Le jeu".into());
    assert_eq!(detail(&config, false), "Toujours : Le jeu · pas lancée");
    config.audio = with_game_app(&config.audio, None);
    let game = &rows(&config.audio)[2];
    let followed = track_detail(Language::Fr, &config, game, Some("Discord.exe"), |_| true);
    assert_eq!(followed, "Suit : Discord");
}

#[test]
fn the_application_of_the_game_track_is_tracked_only_while_that_track_is_recorded() {
    let fixed = with_game_app(&audio(&["Discord.exe"]), Some("Game.exe"));
    let tracked = |audio: &AudioSettings| {
        ["discord.exe", "GAME.EXE", "Zoom.exe"].map(|exe| is_tracked(audio, exe))
    };
    assert_eq!(tracked(&fixed), [true, true, false]);
    let not_recorded = recorded(&fixed, TrackKind::Game, false);
    assert_eq!(tracked(&not_recorded), [true, false, false]);
}

#[test]
fn a_screen_reader_hears_the_number_the_detail_and_the_wait_of_a_track() {
    let label = |number, detail, waits| track_label(Language::Fr, number, "Amis", &[detail], waits);
    assert_eq!(
        label("03", "Discord.exe", true),
        "03 Amis, Discord.exe, Ajoutée : enregistrée après « Appliquer »"
    );
    assert_eq!(label("", "", false), "Amis");
    let chinese = track_label(Language::ZhCn, "03", "Amis", &["Discord.exe"], false);
    assert_eq!(chinese, "03 Amis，Discord.exe");
    let rows = rows(&audio(&["Discord.exe"]));
    let controls = control_labels(Language::Fr, &rows[2]);
    assert_eq!(controls.action, "Retirer Discord");
    assert_eq!(controls.name, "Nom de la piste Discord");
    let game = control_labels(Language::Fr, &rows[3]);
    assert!(game.action.starts_with("Enregistrer "), "{}", game.action);
    let sessions = [session("Zoom.exe", 0.0)];
    let names = BTreeMap::new();
    let open = Open {
        sessions: &sessions,
        windows: &[],
        game_names: &names,
    };
    let found = available(&open, &audio(&[]), "", &Heard::default(), 0);
    assert_eq!(candidate_label(Language::Fr, &found[0]), "Zoom, Zoom.exe");
}

#[test]
fn a_refusal_is_told_and_an_old_level_is_not() {
    let mut state = AudioState::default();
    assert_eq!(state.refusal_text(Language::Fr), "");
    state.refusal = Some(Localized::new("app_already_tracked").with("name", "osu!"));
    assert_eq!(
        state.refusal_text(Language::Fr),
        "« osu! » a déjà sa piste."
    );
    state.hear(Ok(vec![session("Zoom.exe", 0.5)]), 50);
    assert_eq!(state.level_of("Zoom.exe"), 0.5);
    state.hear(Err(Localized::new("internal_error")), 100);
    assert_eq!(state.level_of("Zoom.exe"), 0.0);
}

#[test]
fn a_single_list_of_devices_that_windows_refuses_is_told() {
    let refused = || Err(Localized::new("internal_error"));
    let mut outputs = AudioState::default();
    outputs.outputs.answered(refused());
    outputs.inputs.answered(Ok(Vec::new()));
    let mut inputs = AudioState::default();
    inputs.outputs.answered(Ok(Vec::new()));
    inputs.inputs.answered(refused());
    for state in [outputs, inputs] {
        assert_ne!(state.devices_error(Language::Fr), "");
        assert_eq!(state.apps.error_text(Language::Fr), "");
    }
}

#[test]
fn the_sounds_of_palaclips_are_only_told_when_the_mix_holds_them() {
    let mut audio = audio(&[]);
    audio.desktop_in_full_mix = true;
    assert!(!records_own_sounds(&audio));
    let mut all = with_desktop_choice(&audio, "");
    assert!(records_own_sounds(&all));
    all.desktop_in_full_mix = false;
    assert!(!records_own_sounds(&all));
}

#[derive(Debug, Clone)]
enum Change {
    Rename(String),
    Offset(i32),
    Record(bool),
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        "[a-zA-Z ]{0,8}".prop_map(Change::Rename),
        SYNC_OFFSET_RANGE_MS.prop_map(Change::Offset),
        any::<bool>().prop_map(Change::Record),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_levels_are_in_the_order_of_the_tracks_the_engine_records(
        (mix, microphone, game, desktop) in any::<(bool, bool, bool, bool)>(),
        enabled in prop::collection::vec(any::<bool>(), 0..5)
    ) {
        let exes: Vec<String> = (0..enabled.len()).map(|index| format!("app{index}.exe")).collect();
        let mut config = EngineConfig {
            audio: audio(&exes.iter().map(String::as_str).collect::<Vec<_>>()),
            ..EngineConfig::default()
        };
        let audio = &mut config.audio;
        audio.record_full_mix = mix;
        audio.record_microphone = microphone;
        audio.auto_game_track = game;
        audio.desktop_in_full_mix = desktop;
        for (track, enabled) in audio.app_tracks.iter_mut().zip(enabled) {
            track.enabled = enabled;
        }
        let shown = rows(&config.audio);
        let running = running_tracks(&config.audio, true);
        let titles = running.iter().map(|key| {
            let row = shown.iter().find(|row| row.key == *key).expect("row");
            (row.kind, row.label.clone())
        });
        let recorded = track_descriptors(&config).into_iter();
        let recorded = recorded.map(|track| (track.kind, track.title));
        prop_assert_eq!(titles.collect::<Vec<_>>(), recorded.collect::<Vec<_>>());
    }

    #[test]
    fn a_change_of_a_track_leaves_the_others_alone_and_can_be_saved(
        changes in prop::collection::vec((0..5_usize, change()), 1..20)
    ) {
        let mut config = EngineConfig {
            audio: audio(&["Discord.exe", "Spotify.exe"]),
            ..EngineConfig::default()
        };
        for (index, change) in changes {
            let before = rows(&config.audio);
            let row = &before[index];
            let next = match &change {
                Change::Rename(typed) => match name_choice(&before, &row.key, typed) {
                    NameChoice::Rename(name) => renamed(&config.audio, row, &name),
                    NameChoice::Keep | NameChoice::Taken(_) => config.audio.clone(),
                },
                Change::Offset(ms) => with_offset(&config.audio, row, *ms),
                Change::Record(on) => recorded(&config.audio, row.kind, *on),
            };
            config.audio = next;
            prop_assert!(config.validate().is_ok(), "{change:?}");
            let after = rows(&config.audio);
            for (place, (old, new)) in before.iter().zip(&after).enumerate() {
                if place != index {
                    prop_assert_eq!(old, new);
                }
            }
            match change {
                Change::Offset(ms) => prop_assert_eq!(after[index].offset, ms),
                Change::Record(on) if row.kind != TrackKind::Application => {
                    prop_assert_eq!(after[index].enabled, on);
                }
                Change::Record(_) => prop_assert_eq!(row, &after[index]),
                Change::Rename(typed) => {
                    prop_assert_eq!(row.offset, after[index].offset);
                    if let NameChoice::Rename(name) = name_choice(&before, &row.key, &typed) {
                        prop_assert_eq!(&after[index].label, &name);
                    }
                }
            }
        }
    }
}

#[test]
fn an_added_application_whose_name_is_taken_gets_a_number() {
    let mut audio = AudioSettings::default();
    let game = audio.game_title().to_uppercase();
    let added = [
        ("a.exe", "Player"),
        ("b.exe", "player"),
        ("c.exe", "Player"),
    ];
    for (exe, name) in added.into_iter().chain([("d.exe", game.as_str())]) {
        audio = with_new_app(&audio, exe, name);
    }
    let labels: Vec<&str> = audio
        .app_tracks
        .iter()
        .map(|track| track.label.as_str())
        .collect();
    let last = format!("{game} (2)");
    assert_eq!(
        labels,
        ["Player", "player (2)", "Player (3)", last.as_str()]
    );
}

#[test]
fn the_offset_and_the_gain_are_said_only_once_changed() {
    let mut audio = audio(&["Discord.exe"]);
    let said = |audio: &AudioSettings| -> Vec<Vec<String>> {
        let rows = rows(audio);
        let told = |row| tuning(Language::Fr, row, false);
        rows.iter().map(told).collect()
    };
    assert!(said(&audio).iter().all(Vec::is_empty));
    audio.full_mix_sync_offset_ms = 5;
    audio.microphone_sync_offset_ms = -420;
    audio.microphone_gain_db = 3.0;
    audio.app_tracks[0].sync_offset_ms = 12;
    assert_eq!(
        said(&audio),
        [
            vec!["Décalage : +5 ms"],
            vec!["Décalage : \u{2212}420 ms", "Gain : +3 dB"],
            vec!["Décalage : +12 ms"],
            vec![],
        ]
    );
    let open = rows(&audio).remove(1);
    assert!(tuning(Language::Fr, &open, true).is_empty());
}

use std::collections::BTreeMap;

use palaclips_engine::sources::AppSession;

use super::candidates::{Heard, Open, available, in_shown_order};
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
    let running = running(&saved, true, false);
    assert_eq!(meter_index(&running, "game"), Some(3));
    let rows = rows(&draft);
    let waiting: Vec<bool> = rows
        .iter()
        .map(|row| waits_for_apply(row, &running, true, false))
        .collect();
    assert_eq!(waiting, [false, false, false, true, false]);
    assert!(super::running(&saved, false, false).is_empty());
    assert!(super::running(&saved, true, true).is_empty());
    assert!(!waits_for_apply(&rows[3], &[], true, true));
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
fn a_typed_number_is_rounded_and_kept_in_its_range() {
    assert_eq!(typed_number(" 12,6 ", &OFFSET_MS), Some(13));
    assert_eq!(typed_number("-5000", &OFFSET_MS), Some(-1000));
    assert_eq!(typed_number("99", &GAIN_DB), Some(20));
    assert_eq!(typed_number("", &GAIN_DB), None);
    assert_eq!(typed_number("abc", &GAIN_DB), None);
    assert_eq!(typed_number("NaN", &GAIN_DB), None);
}

#[test]
fn the_cost_of_many_tracks_is_only_said_past_the_calm_count() {
    let exes: Vec<String> = (0..14).map(|index| format!("app{index}.exe")).collect();
    let names: Vec<&str> = exes.iter().map(String::as_str).collect();
    assert_eq!(many_tracks_text(Language::Fr, &audio(&names[..12])), None);
    let said = many_tracks_text(Language::Fr, &audio(&names)).expect("text");
    assert!(
        said.starts_with("2 pistes d'applis au-delà de 12"),
        "{said}"
    );
    assert!(said.contains("10 %"), "{said}");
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
    let mut choices = desktop_choices(Language::Fr, &devices);
    let labels: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Tous les sons sauf PalaClips",
            "Par défaut (Casque)",
            "Casque",
            "Écran"
        ]
    );
    assert_eq!(device_choices(Language::Fr, &[])[0].label, "Par défaut");
    let audio = audio(&[]);
    let mut index = |audio| chosen(Language::Fr, &mut choices, desktop_choice(audio));
    assert_eq!(index(&audio), 0);
    let on_screen = with_desktop_choice(&audio, "b");
    assert_eq!(index(&on_screen), 3);
    let default = with_desktop_choice(&on_screen, "");
    assert_eq!(default.output_device_id, None);
    assert_eq!(index(&default), 1);
    let gone = with_desktop_choice(&audio, "unplugged");
    assert_eq!(index(&gone), 4);
    assert_eq!(choices[4].label, "Appareil débranché");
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

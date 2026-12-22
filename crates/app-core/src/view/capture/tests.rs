use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::games::exe_stem;

use super::super::steps::{Step, neighbour_in_rows};
use super::*;
use crate::testing::capture_started;

fn monitor(device: &str, primary: bool) -> TargetInfo {
    TargetInfo::Monitor {
        device_name: device.into(),
        monitor_path: Some(format!("path-{device}")),
        name: format!("Écran {device}"),
        width: 2560,
        height: 1440,
        refresh_rate: 240,
        primary,
    }
}

pub(super) fn window(exe: &str, title: &str, process_id: u32, minimized: bool) -> TargetInfo {
    TargetInfo::Window {
        exe_name: exe.into(),
        app_name: exe_stem(exe).to_owned(),
        title: title.into(),
        process_id,
        width: 1280,
        height: 720,
        minimized,
    }
}

fn targets() -> Vec<TargetInfo> {
    vec![
        monitor("one", true),
        monitor("two", false),
        window("game.exe", "Game - menu", 10, false),
        window("game.exe", "Game - match", 11, false),
        window("notes.exe", "Notes", 12, true),
    ]
}

fn capturing(target: CaptureTarget) -> EngineConfig {
    EngineConfig {
        capture: target,
        ..EngineConfig::default()
    }
}

fn window_target(exe: &str, hint: Option<&str>) -> CaptureTarget {
    CaptureTarget::Window {
        exe_name: exe.into(),
        title_hint: hint.map(str::to_owned),
    }
}

fn shown(config: &EngineConfig) -> Board {
    board(&targets(), config, None, Language::Fr)
}

#[test]
fn a_screen_says_its_size_its_rate_and_whether_it_is_the_main_one() {
    let board = shown(&EngineConfig::default());
    assert_eq!(board.monitors[0].detail, "2560×1440 · 240 Hz · principal");
    assert_eq!(board.monitors[1].detail, "2560×1440 · 240 Hz");
    assert_eq!(board.selected.as_deref(), Some("monitor:path-one"));
}

#[test]
fn a_saved_screen_is_found_by_its_path_then_by_its_name() {
    let by_path = capturing(CaptureTarget::Monitor {
        device_name: "gone".into(),
        monitor_path: Some("PATH-TWO".into()),
    });
    assert_eq!(
        shown(&by_path).selected.as_deref(),
        Some("monitor:path-two")
    );
    let by_name = capturing(CaptureTarget::Monitor {
        device_name: "TWO".into(),
        monitor_path: None,
    });
    assert_eq!(
        shown(&by_name).selected.as_deref(),
        Some("monitor:path-two")
    );
}

#[test]
fn a_saved_window_is_found_by_its_title_then_by_its_application() {
    let hinted = capturing(window_target("GAME.exe", Some("match")));
    assert_eq!(
        shown(&hinted).selected.as_deref(),
        Some("window:11:Game - match")
    );
    let other_title = capturing(window_target("game.exe", Some("lobby")));
    assert_eq!(
        shown(&other_title).selected.as_deref(),
        Some("window:10:Game - menu")
    );
}

#[test]
fn a_window_takes_the_name_given_to_its_game() {
    let mut config = EngineConfig::default();
    config
        .storage
        .game_names
        .insert("game.exe".into(), "Mon jeu".into());
    let board = shown(&config);
    assert_eq!(board.windows[0].name, "Mon jeu");
    assert_eq!(board.windows[2].name, "notes");
    assert_eq!(board.windows[2].state, CardState::Minimized);
}

#[test]
fn a_saved_screen_that_is_unplugged_comes_first_and_stays_chosen() {
    let unplugged = capturing(CaptureTarget::Monitor {
        device_name: r"\\.\DISPLAY3".into(),
        monitor_path: Some("path-three".into()),
    });
    let board = shown(&unplugged);
    let screen = &board.monitors[0];
    assert_eq!(
        (screen.kind, screen.state),
        (CardKind::Monitor, CardState::Closed)
    );
    assert_eq!(screen.detail, r"\\.\DISPLAY3");
    assert_eq!(board.selected.as_ref(), Some(&screen.key));
    assert_eq!(board.focus_key(None).as_ref(), Some(&screen.key));
    assert_eq!(card_label(Language::Fr, screen), "Écran choisi, débranché");
    let placeholder = placeholder_key(screen, false);
    assert_eq!(placeholder, Some("settings.capture.unplugged"));
    assert!(!board.live(&[]).contains(&screen.key), "nothing to preview");
}

#[test]
fn a_saved_window_that_is_closed_comes_first_and_stays_chosen() {
    let config = capturing(window_target("Absent.exe", None));
    let board = shown(&config);
    let closed = &board.windows[0];
    assert_eq!(closed.state, CardState::Closed);
    assert_eq!(
        (closed.name.as_str(), closed.detail.as_str()),
        ("Absent", "Absent.exe")
    );
    assert_eq!(board.selected.as_deref(), Some("closed:Absent.exe"));
    assert_eq!(card_label(Language::Fr, closed), "Absent, pas lancée");
    assert_eq!(
        placeholder_key(closed, false),
        Some("settings.capture.notLaunched")
    );
    assert_eq!(board.focus_key(None).as_deref(), Some("closed:Absent.exe"));
}

#[test]
fn two_windows_that_nothing_tells_apart_are_one_card() {
    let mut list = targets();
    list.push(window("game.exe", "Game - menu", 10, false));
    list.push(window("game.exe", "Game - menu", 13, false));
    let config = EngineConfig::default();
    let board = board(&list, &config, None, Language::Fr);
    let keys: Vec<&str> = board.windows.iter().map(|card| card.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "window:10:Game - menu",
            "window:11:Game - match",
            "window:12:Notes",
            "window:13:Game - menu"
        ]
    );
}

#[test]
fn a_screen_reader_hears_which_card_is_recorded() {
    assert_eq!(card_description(Language::Fr, true), "En capture");
    assert_eq!(card_description(Language::Fr, false), "");
}

#[test]
fn the_badge_follows_the_captured_target() {
    let captured = EngineConfig::default();
    let draft = capturing(window_target("game.exe", Some("menu")));
    let shown = |armed, status: &AppStatus| {
        let captured = captured_target(armed, status, &captured);
        board(&targets(), &draft, captured.as_ref(), Language::Fr)
    };
    let armed = shown(true, &AppStatus::default());
    assert_eq!(armed.selected.as_deref(), Some("window:10:Game - menu"));
    assert_eq!(armed.capturing.as_deref(), Some("monitor:path-one"));
    assert_eq!(shown(false, &AppStatus::default()).capturing, None);
}

#[test]
fn a_window_replaced_by_its_screen_is_not_said_to_be_captured() {
    let config = capturing(window_target("game.exe", Some("menu")));
    let captured = |status: &AppStatus| {
        let target = captured_target(true, status, &config);
        board(&targets(), &config, target.as_ref(), Language::Fr).capturing
    };
    let mut status = AppStatus::default();
    let mut start = |code| {
        let mut started = capture_started(&[]);
        if let EngineEvent::CaptureStarted { source, .. } = &mut started {
            *source = Localized::new(code).with("exe", "game.exe");
        }
        status.apply(&started);
        captured(&status)
    };
    assert_eq!(start("source_window_fallback"), None);
    let window = Some("window:10:Game - menu".to_owned());
    assert_eq!(start("source_window"), window);
}

#[test]
fn every_screen_and_six_windows_at_most_are_live() {
    let mut list = vec![monitor("one", true)];
    list.extend((0..8).map(|index| window("app.exe", &format!("w{index}"), index, index == 1)));
    let config = EngineConfig::default();
    let board = board(&list, &config, None, Language::Fr);
    let live = board.live(&[]);
    assert_eq!(live.len(), 7);
    assert_eq!(live[0], "monitor:path-one");
    assert!(!live.contains(&"window:1:w1".to_owned()));
    assert!(!live.contains(&"window:7:w7".to_owned()));
    let kept = board.live(&["window:7:w7".into(), "window:99:gone".into()]);
    assert_eq!(kept[1], "window:7:w7");
    assert_eq!(kept.len(), 7);
}

#[test]
fn a_seventh_preview_takes_the_place_of_the_oldest_window() {
    let live: Vec<String> = ["monitor:a".to_owned()]
        .into_iter()
        .chain((0..6).map(|index| format!("window:{index}:w")))
        .collect();
    let next = with_preview(&live, "window:9:w");
    assert_eq!(next.len(), 7);
    assert_eq!(next[0], "monitor:a");
    assert!(!next.contains(&"window:0:w".to_owned()));
    assert_eq!(next.last().map(String::as_str), Some("window:9:w"));
    let few = with_preview(&live[..3], "window:9:w");
    assert_eq!(few.len(), 4);
}

#[test]
fn only_a_live_window_that_is_not_shown_offers_its_preview() {
    let board = shown(&EngineConfig::default());
    let live = vec![board.windows[0].key.clone()];
    assert!(!offers_preview(&board.windows[0], &live));
    assert!(offers_preview(&board.windows[1], &live));
    assert!(!offers_preview(&board.windows[2], &live));
    assert!(!offers_preview(&board.monitors[0], &live));
}

#[test]
fn a_live_card_only_says_something_when_its_preview_failed() {
    let board = shown(&EngineConfig::default());
    let window = &board.windows[0];
    assert_eq!(placeholder_key(window, false), None);
    assert_eq!(
        placeholder_key(window, true),
        Some("settings.capture.previewUnavailable")
    );
    assert_eq!(
        placeholder_key(&board.windows[2], true),
        Some("settings.capture.minimized")
    );
    assert_eq!(preview_label(Language::Fr, window), "Aperçu de game");
    assert_eq!(
        with_target(&EngineConfig::default(), window).capture,
        window.target
    );
}

#[test]
fn the_focus_stays_on_its_card_else_goes_to_the_chosen_one() {
    let board = shown(&EngineConfig::default());
    assert_eq!(
        board.focus_key(Some("window:12:Notes")).as_deref(),
        Some("window:12:Notes")
    );
    assert_eq!(
        board.focus_key(Some("window:0:gone")).as_deref(),
        Some("monitor:path-one")
    );
    assert_eq!(Board::default().focus_key(None), None);
}

#[test]
fn the_arrows_cross_from_the_screens_to_the_windows() {
    let board = shown(&EngineConfig::default());
    let rows = board.rows(2);
    assert_eq!(rows, vec![0..2, 2..4, 4..5]);
    assert_eq!(neighbour_in_rows(&rows, 1, Step::Down), 3);
    assert_eq!(neighbour_in_rows(&rows, 3, Step::Down), 4);
    assert_eq!(neighbour_in_rows(&rows, 4, Step::Up), 2);
    assert_eq!(neighbour_in_rows(&rows, 1, Step::Right), 2);
    assert_eq!(neighbour_in_rows(&rows, 0, Step::Up), 0);
    assert_eq!(board.rows(3), vec![0..2, 2..5]);
}

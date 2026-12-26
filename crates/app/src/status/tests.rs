use std::collections::HashSet;

use palaclips_app_core::hotkeys::{HotkeyAction, Hotkeys};
use palaclips_app_core::settings::Theme;
use palaclips_app_core::testing::{
    SCREEN, Scratch, TestApp, capture_started, descriptors, wait_until,
};
use palaclips_app_core::view::tracks::APP_COLORS;
use palaclips_app_core::{AppEvent, i18n};
use palaclips_engine::events::{EngineState, SaveOrigin, Severity, TrackKind, TrackState};
use palaclips_engine::library::{ClipSummary, thumbnail_from_file};
use slint::Model;
use slint::language::ColorScheme;
use slint::platform::{Key, PointerEventButton};
use slint::private_unstable_api::re_exports::{
    AccessibilityAction, AccessibleRole, AccessibleStringProperty, ItemRc,
};

use super::*;
use crate::pictures::Pictures;
use crate::testing::{
    Opened, Screen, ask_focus, draw_without_a_screen, inside, is_enabled, label, state_changed,
};
use crate::tiles::FIRST_APPLICATION_COLOR;
use crate::ui::{Motion, Place, TrackPalette};

mod alerts;
mod recent;
mod screen_reader;

fn page_on_screen(app: &TestApp) -> (Rc<StatusPage>, Screen) {
    let screen = draw_without_a_screen();
    let ui = MainWindow::new().expect("window");
    let worker = Rc::new(Worker::start(&app.core).expect("worker"));
    let page = StatusPage::new(
        &ui,
        &app.core,
        &worker,
        &LevelMeters::new(&ui, &app.core),
        &Pictures::new(&worker),
    );
    page.refresh();
    (page, screen)
}

fn receive(app: &TestApp, page: &Rc<StatusPage>, event: EngineEvent) {
    app.receive(event.clone());
    page.receive(&event);
}

const TRACKS: [(&str, TrackKind); 2] = [("Mix", TrackKind::Mix), ("Micro", TrackKind::Microphone)];

fn alert(code: &'static str) -> EngineEvent {
    EngineEvent::Alert {
        severity: Severity::Warning,
        text: Localized::new(code),
        message: String::new(),
    }
}

fn clip(path: &str, thumbnail: Option<&std::path::Path>) -> ClipSummary {
    ClipSummary {
        path: path.into(),
        game: String::new(),
        modified_ms: 0,
        size_bytes: 1,
        duration_secs: 1.0,
        tracks: Vec::new(),
        thumbnail: thumbnail.map(|path| path.to_string_lossy().into_owned()),
    }
}

fn speak_english(app: &TestApp) {
    let english = i18n::LanguageSetting::En;
    app.core
        .update(|settings| settings.language = english)
        .expect("language");
}

fn estimate(height: u32) -> ReplayEstimate {
    ReplayEstimate {
        source_width: 2560,
        source_height: 1440,
        width: 1280,
        height,
        video_kbps: 1_000,
        audio_tracks: 1,
        bytes: 1,
        file_bytes_per_minute: 1,
    }
}

fn every_event() -> Vec<EngineEvent> {
    vec![
        capture_started(&TRACKS),
        EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        },
        EngineEvent::SourceChanged {
            source_mode: SCREEN,
        },
        EngineEvent::TracksRenamed {
            tracks: descriptors(&TRACKS),
        },
        EngineEvent::TrackChanged {
            track: 0,
            title: "Mix".into(),
            state: TrackState::Capturing,
            source: None,
        },
        EngineEvent::GameNamed {
            exe_name: "game.exe".into(),
            name: "Game".into(),
        },
        EngineEvent::AudioLevels {
            levels: vec![0.5, 0.1],
        },
        EngineEvent::ReplayStats {
            buffered_secs: 12.0,
            bytes: 1024,
        },
        EngineEvent::PerformanceStats {
            cpu_percent: Some(1.0),
            cpu_max_percent: Some(2.0),
            engine_bytes: Some(1024),
            buffer_bytes: 1024,
            buffered_secs: 12.0,
            capture: None,
        },
        EngineEvent::PostRoll {
            ends_in_secs: Some(10.0),
        },
        EngineEvent::ClipSaved {
            path: "clip.mp4".into(),
            duration_secs: 30.0,
            save_latency_ms: 10,
            thumbnail: None,
            origin: SaveOrigin::Replay,
        },
        EngineEvent::RecordingStats {
            elapsed_secs: 1.0,
            bytes: 1,
        },
        alert("disk_almost_full"),
        alert("recording_recovered"),
        EngineEvent::AlertCleared {
            code: "recording_recovered",
        },
    ]
}

#[test]
fn the_open_page_follows_every_event_of_the_engine() {
    let app = TestApp::new("page-events");
    let (page, _screen) = page_on_screen(&app);
    for event in every_event() {
        receive(&app, &page, event);
    }
    let shown = Status::get(&page.ui);
    assert!(shown.get_replay().armed);
    assert_eq!(shown.get_tracks().row_count(), 2);
    assert_eq!(shown.get_saved_count(), 1);
    assert_eq!(shown.get_alerts().row_count(), 1);
    shown.invoke_dismiss("disk_almost_full".into());
    assert_eq!(shown.get_alerts().row_count(), 0);

    let stopped = EngineEvent::StateChanged {
        state: EngineState::Idle,
    };
    receive(&app, &page, stopped);
    assert!(!shown.get_replay().armed);
}

#[test]
fn every_button_answers_even_without_an_engine() {
    let app = TestApp::new("page-buttons");
    let (page, _screen) = page_on_screen(&app);
    let status = Status::get(&page.ui);
    let actions: [&dyn Fn(); 4] = [
        &|| status.invoke_save(),
        &|| status.invoke_toggle_replay(),
        &|| status.invoke_finish_clip(),
        &|| status.invoke_toggle_recording(),
    ];
    for action in actions {
        status.set_action_error(SharedString::new());
        action();
        let error = status.get_action_error();
        assert!(
            error.starts_with(char::is_uppercase) && error.ends_with('.'),
            "{error}"
        );
    }
    status.invoke_toggle_performance();
    assert!(status.get_performance_open() && app.core.performance_open());
}

#[test]
fn every_button_asks_the_engine_for_its_own_action() {
    let app = TestApp::with_engine("page-button-actions");
    let (page, _screen) = page_on_screen(&app);
    let status = Status::get(&page.ui);
    let announced = || -> Vec<&str> {
        let alerts = app.core.status().expect("status").alerts;
        alerts.iter().map(|alert| alert.text.code).collect()
    };
    receive(
        &app,
        &page,
        EngineEvent::StateChanged {
            state: EngineState::Recording,
        },
    );
    status.invoke_toggle_recording();
    assert!(page.state.borrow().pending.recording_locked());
    assert!(status.get_replay().armed);
    page.state.borrow_mut().pending.refused();

    status.invoke_finish_clip();
    assert!(!page.state.borrow().pending.recording_locked());
    assert!(status.get_replay().armed);
    app.core.set_performance_panel(true);
    app.shell.wait_for(|event| {
        matches!(
            event,
            AppEvent::Engine(EngineEvent::PerformanceStats { .. })
        )
    });
    assert!(announced().is_empty());

    status.invoke_toggle_replay();
    assert!(status.get_action_error().contains("arrête-le avant"));
    assert!(!page.state.borrow().pending.recording_locked());
    let armed = EngineEvent::StateChanged {
        state: EngineState::ReplayArmed,
    };
    receive(&app, &page, armed);

    status.invoke_toggle_replay();
    assert_eq!(
        status.get_replay().phase.as_str(),
        i18n::text(app.core.language(), "status.phase.disarming")
    );
    status.invoke_save();
    wait_until(|| !announced().is_empty());
    assert_eq!(announced(), ["clip_save_failed"]);
    assert_eq!(status.get_action_error(), "");
}

#[test]
fn each_estimate_is_shown_on_its_own_cell() {
    let app = TestApp::new("page-estimates");
    let (page, _screen) = page_on_screen(&app);
    let shown = Status::get(&page.ui);
    page.estimated((Some(estimate(720)), Some(estimate(1080))));
    assert!(shown.get_replay().quality.format.starts_with("720p"));
    assert!(shown.get_recording().quality.format.starts_with("1080p"));
    page.estimated((Some(estimate(720)), None));
    assert!(shown.get_replay().quality.format.starts_with("720p"));
    assert_eq!(shown.get_recording().quality.format, "");
}

#[test]
fn the_countdown_only_runs_while_a_clip_ends_on_a_page_that_is_shown() {
    let app = TestApp::new("page-countdown");
    let (page, _screen) = page_on_screen(&app);
    let post_roll = |ends_in_secs| EngineEvent::PostRoll { ends_in_secs };
    page.show();
    assert!(!page.timers.countdown.running());
    receive(&app, &page, post_roll(Some(10.0)));
    assert!(page.timers.countdown.running());
    page.hide();
    assert!(!page.timers.countdown.running());
    page.show();
    assert!(page.timers.countdown.running());
    receive(&app, &page, post_roll(None));
    assert!(!page.timers.countdown.running());
}

#[test]
fn a_hidden_page_shows_what_it_missed_once_it_is_back() {
    let app = TestApp::new("page-hidden");
    let (page, _screen) = page_on_screen(&app);
    let shown = Status::get(&page.ui);
    page.hide();
    for event in every_event() {
        receive(&app, &page, event);
    }
    assert!(!shown.get_replay().armed);
    assert_eq!(shown.get_tracks().row_count(), 0);
    page.show();
    assert!(shown.get_replay().armed);
    assert_eq!(shown.get_tracks().row_count(), 2);
    assert_eq!(shown.get_saved_count(), 1);
}

#[test]
fn a_dismissed_alert_that_comes_back_while_the_page_is_hidden_is_shown() {
    let app = TestApp::new("page-alert-back");
    let (page, _screen) = page_on_screen(&app);
    let shown = Status::get(&page.ui);
    receive(&app, &page, alert("disk_almost_full"));
    shown.invoke_dismiss("disk_almost_full".into());
    page.hide();
    page.show();
    assert_eq!(shown.get_alerts().row_count(), 0);
    page.hide();
    let cleared = EngineEvent::AlertCleared {
        code: "disk_almost_full",
    };
    receive(&app, &page, cleared);
    receive(&app, &page, alert("disk_almost_full"));
    page.show();
    assert_eq!(shown.get_alerts().row_count(), 1);
}

#[test]
fn a_clip_saved_while_the_page_is_hidden_stays_new_until_it_is_shown() {
    let app = TestApp::new("page-fresh");
    let (page, _screen) = page_on_screen(&app);
    let saved = every_event()
        .into_iter()
        .find(|event| matches!(event, EngineEvent::ClipSaved { .. }))
        .expect("saved clip");
    page.hide();
    receive(&app, &page, saved);
    page.hide();
    assert!(page.state.borrow().fresh.is_some());
    page.show();
    page.hide();
    assert!(page.state.borrow().fresh.is_none());
}

#[test]
fn every_track_has_a_color_of_its_own_in_both_themes() {
    let app = TestApp::new("page-colors");
    let (page, _screen) = page_on_screen(&app);
    let known = FIRST_APPLICATION_COLOR as usize + APP_COLORS as usize;
    for theme in [Theme::Dark, Theme::Light] {
        window::apply_theme(&page.ui, theme);
        let colors = TrackPalette::get(&page.ui).get_colors();
        let different: HashSet<u32> = colors.iter().map(|color| color.as_argb_encoded()).collect();
        assert_eq!((colors.row_count(), different.len()), (known, known));
    }
}

#[test]
fn only_a_recording_is_red_in_both_themes() {
    let app = TestApp::new("only-recording-red");
    let opened = Opened::at(&app, Place::Status);
    let started = capture_started(&TRACKS);
    app.receive(started.clone());
    opened.receive(started);
    for view in [Place::Status, Place::Gallery, Place::Capture] {
        crate::ui::Shell::get(opened.page.ui()).invoke_open_view(view);
        for (scheme, red) in [
            (ColorScheme::Dark, [0xff, 0x4d, 0x5e]),
            (ColorScheme::Light, [0xd9, 0x26, 0x39]),
        ] {
            crate::ui::Palette::get(opened.page.ui()).set_color_scheme(scheme);
            for (state, shown) in [
                (EngineState::Idle, false),
                (EngineState::ReplayArmed, false),
                (EngineState::Recording, true),
            ] {
                app.receive(state_changed(state));
                opened.receive(state_changed(state));
                let pixels = opened.screen.after(1000);
                let is_red = pixels
                    .iter()
                    .any(|pixel| [pixel.r, pixel.g, pixel.b] == red);
                assert_eq!(is_red, shown, "{view:?} {scheme:?} {state:?}");
            }
        }
    }
}

#[test]
fn the_replay_is_disarmed_from_its_button_but_not_during_a_recording() {
    let app = TestApp::with_engine("page-disarm-button");
    let opened = Opened::at(&app, Place::Status);
    let button = |state| {
        app.receive(state_changed(state));
        opened.receive(state_changed(state));
        opened.settle();
        opened.item(AccessibleRole::Button, "Désarmer")
    };
    let said = |item: &ItemRc| {
        let said = item.accessible_string_property(AccessibleStringProperty::Description);
        said.unwrap_or_default().to_string()
    };
    let armed = button(EngineState::ReplayArmed);
    assert!(is_enabled(&armed));
    assert_eq!(said(&armed), "");

    let recording = button(EngineState::Recording);
    assert!(!is_enabled(&recording));
    assert!(said(&recording).contains("arrête-le avant de désarmer"));
    opened.click(inside(&recording, 0.5, 0.5), PointerEventButton::Left);
    ask_focus(opened.window(), &recording);
    opened.press(Key::Return);
    assert_eq!(app.core.state(), EngineState::Recording);
    assert_eq!(Status::get(opened.page.ui()).get_action_error(), "");
}

#[test]
fn only_a_shortcut_that_works_is_announced_with_the_keys_of_the_language() {
    let app = TestApp::new("page-shortcuts");
    let keys = Hotkeys::default()
        .with(HotkeyAction::SaveReplay, Some("Ctrl+Shift+S".into()))
        .with(HotkeyAction::ToggleRecording, Some("Shift+F9".into()));
    app.core.set_hotkeys(&keys).expect("free");
    let opened = Opened::at(&app, Place::Status);
    let shown = Status::get(opened.page.ui());
    let announced = || {
        let words = shown.get_empty_words();
        let keys = words.iter().filter(|word| word.key).map(|word| word.text);
        (keys.collect::<Vec<_>>(), shown.get_save_keys())
    };
    let french = SharedString::from("Ctrl+Maj+S");
    assert_eq!(announced(), (vec![french.clone()], french.clone()));
    assert!(shown.get_empty_hint().contains(french.as_str()));
    assert_eq!(shown.get_record_keys(), "Maj+F9");

    app.shell.take_shortcut("Ctrl+Shift+S");
    app.core.resume_hotkeys();
    opened.page.refresh();
    assert_eq!(announced(), (Vec::new(), SharedString::new()));
    let hint = i18n::text(app.core.language(), "clips.emptyNoKeys");
    assert_eq!(shown.get_empty_hint(), hint);
    assert_eq!(shown.get_record_keys(), "Maj+F9");
}

#[test]
fn an_unreachable_folder_is_not_shown_as_an_empty_one() {
    let app = TestApp::new("page-unreachable");
    let (page, _screen) = page_on_screen(&app);
    page.library_loaded(Err(Localized::new("internal_error")), None);
    let status = Status::get(&page.ui);
    assert_ne!(status.get_clips_error(), "");
    assert!(!status.get_clips_loaded());
    page.library_loaded(Ok(Vec::new()), None);
    assert_eq!(status.get_clips_error(), "");
    assert!(status.get_clips_loaded());
}

#[test]
fn an_alert_slides_in_only_when_windows_allows_motion() {
    let app = TestApp::new("page-alert-motion");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    for allowed in [true, false] {
        Motion::get(&page.ui).set_allowed(allowed);
        receive(&app, &page, alert("disk_almost_full"));
        let arrived = screen.after(0);
        assert_eq!(screen.after(1000) != arrived, allowed);
        let cleared = EngineEvent::AlertCleared {
            code: "disk_almost_full",
        };
        receive(&app, &page, cleared);
        screen.pass(0);
    }
}

#[test]
fn a_new_clip_slides_into_its_place() {
    let app = TestApp::new("page-clip-motion");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    let draw = |fresh: Option<&str>| {
        page.state.borrow_mut().fresh = fresh.map(Into::into);
        page.library_loaded(Ok(Vec::new()), None);
        screen.pass(0);
        let card = clip("clip.mp4", None);
        page.library_loaded(Ok(vec![card]), None);
        (screen.after(0), screen.after(1000))
    };
    let (placed, still) = draw(None);
    assert!(placed == still);
    let (arrived, settled) = draw(Some("clip.mp4"));
    assert!(arrived != settled);
    assert!(settled == still);
    Motion::get(&page.ui).set_allowed(false);
    let (arrived, settled) = draw(Some("clip.mp4"));
    assert!(arrived == still && settled == still);
}

#[test]
fn every_saved_clip_flashes_the_tracks_then_lets_them_go() {
    let app = TestApp::new("page-flash");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    receive(&app, &page, every_event().remove(0));
    let status = Status::get(&page.ui);
    for _ in 0..2 {
        let rest = screen.after(1000);
        status.set_saved_count(status.get_saved_count() + 1);
        screen.pass(0);
        assert!(screen.after(40) != rest, "flash");
        assert!(screen.after(60) != rest, "fade");
        assert!(screen.after(1000) == rest, "rest");
    }
}

#[test]
fn a_change_of_the_library_is_read_after_a_pause() {
    let app = TestApp::new("page-library-changed");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    let waiting = || page.state.borrow().library.due_at().is_some();
    let change = |name: &str| LibraryChange {
        removed: vec![name.into()],
    };
    page.library_changed(change("a.mp4"));
    page.library_changed(change("b.mp4"));
    screen.pass(0);
    assert!(waiting(), "read before the pause");
    let due_at = page.state.borrow().library.due_at().expect("due");
    std::thread::sleep(due_at.saturating_duration_since(Instant::now()));
    screen.pass(1000);
    assert!(!waiting(), "never read");
}

#[test]
fn the_pictures_of_the_clips_come_after_the_clips_themselves() {
    let app = TestApp::new("page-pictures");
    let dir = Scratch::new("page-pictures-files");
    let file = dir.join("thumbnail.jpg");
    thumbnail_from_file(&app.video_clip("clip"), &file).expect("thumbnail");
    let opened = Opened::at(&app, Place::Status);
    opened.work_done();
    let clips = (0..10).map(|index| clip(&format!("{index}.mp4"), Some(&file)));
    let without = clip("without.mp4", None);
    let cards = || -> Vec<(bool, bool)> {
        let cards = Status::get(opened.page.ui()).get_clips();
        let state = |card: ClipCard| (card.waiting, card.thumbnail.size().width > 0);
        cards.iter().map(state).collect()
    };
    let page = opened.page.status();
    page.library_loaded(Ok(clips.chain([without]).collect()), None);
    let mut expected = vec![(true, false); 10];
    expected.push((false, false));
    assert_eq!(cards(), expected);
    opened.work_done();
    opened.work_done();
    expected[..10].fill((false, true));
    assert_eq!(cards(), expected);
}

#[test]
fn a_picture_that_could_not_be_read_is_tried_again_with_the_next_list() {
    let app = TestApp::new("page-picture-again");
    let dir = Scratch::new("page-picture-again-files");
    let file = dir.join("thumbnail.jpg");
    std::fs::write(&file, b"not a picture yet").expect("write");
    let opened = Opened::at(&app, Place::Status);
    opened.work_done();
    let shown = || {
        let clips = vec![clip("0.mp4", Some(&file))];
        opened.page.status().library_loaded(Ok(clips), None);
        opened.work_done();
        let card = Status::get(opened.page.ui()).get_clips().row_data(0);
        card.expect("card").thumbnail.size().width > 0
    };
    assert!(!shown());
    thumbnail_from_file(&app.video_clip("clip"), &file).expect("thumbnail");
    assert!(shown());
}

#[test]
fn a_failure_met_again_shows_the_alert_that_was_dismissed() {
    let app = TestApp::new("page-alert-again");
    let (page, _screen) = page_on_screen(&app);
    let shown = Status::get(&page.ui);
    app.core.keep_failure(Localized::new("disk_full"));
    page.refresh();
    shown.invoke_dismiss("disk_full".into());
    assert_eq!(shown.get_alerts().row_count(), 0);
    app.core.keep_failure(Localized::new("disk_full"));
    page.refresh();
    assert_eq!(shown.get_alerts().row_count(), 1);
}

#[test]
fn every_language_fits_in_the_smallest_window() {
    let app = TestApp::new("status-languages");
    let opened = Opened::at(&app, Place::Status);
    opened.resize(900, 600);
    opened.assert_every_language_fits(&app);
    Status::get(opened.page.ui()).invoke_toggle_performance();
    for event in every_event() {
        app.receive(event.clone());
        opened.receive(event);
    }
    for language in [
        i18n::LanguageSetting::Fr,
        i18n::LanguageSetting::En,
        i18n::LanguageSetting::Es,
    ] {
        let chosen = app.core.update(|settings| settings.language = language);
        chosen.expect("language");
        opened.page.refresh();
        opened.settle();
        let more = i18n::text(app.core.language(), "alerts.showDetail");
        while let Some(button) = opened
            .items(AccessibleRole::Button)
            .into_iter()
            .find(|button| label(button) == more)
        {
            button.accessible_action(&AccessibilityAction::Expand);
            opened.settle();
        }
        opened.assert_texts_are_whole(language);
    }
}

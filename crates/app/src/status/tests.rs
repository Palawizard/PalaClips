use std::collections::HashSet;

use palaclips_app_core::settings::Theme;
use palaclips_app_core::testing::{Scratch, TestApp};
use palaclips_app_core::view::tracks::APP_COLORS;
use palaclips_engine::events::{
    EngineState, SaveOrigin, Severity, SourceMode, TrackDescriptor, TrackKind, TrackState,
};
use palaclips_engine::library::{ClipSummary, thumbnail_from_file};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::private_unstable_api::re_exports::{
    AccessibleRole, AccessibleStringProperty, ItemRc, WindowInner,
};
use slint::{LogicalPosition, Model};

use super::*;
use crate::testing::{Screen, ask_focus, draw_without_a_screen, has_focus, is_whole, read_below};
use crate::ui::TrackPalette;

fn page(app: &TestApp) -> Rc<StatusPage> {
    page_on_screen(app).0
}

fn page_on_screen(app: &TestApp) -> (Rc<StatusPage>, Screen) {
    let screen = draw_without_a_screen();
    let ui = MainWindow::new().expect("window");
    let worker = Rc::new(Worker::start(&app.core).expect("worker"));
    let page = StatusPage::new(&ui, &app.core, &worker);
    page.refresh();
    (page, screen)
}

fn receive(app: &TestApp, page: &Rc<StatusPage>, event: EngineEvent) {
    app.receive(event.clone());
    page.receive(&event);
}

fn tracks() -> Vec<TrackDescriptor> {
    let track = |title: &str, kind| TrackDescriptor {
        title: title.into(),
        kind,
    };
    vec![
        track("Mix", TrackKind::Mix),
        track("Micro", TrackKind::Microphone),
    ]
}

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

fn every_event() -> Vec<EngineEvent> {
    let source_mode = SourceMode {
        width: 2560,
        height: 1440,
        refresh_hz: Some(240),
    };
    vec![
        EngineEvent::CaptureStarted {
            source: Localized::new("source_primary_screen"),
            width: 2560,
            height: 1440,
            fps: 60,
            source_mode,
            tracks: tracks(),
        },
        EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        },
        EngineEvent::SourceChanged { source_mode },
        EngineEvent::TracksRenamed { tracks: tracks() },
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
    let page = page(&app);
    for event in every_event() {
        receive(&app, &page, event);
    }
    let shown = Status::get(&page.ui);
    assert!(shown.get_replay().armed);
    assert_eq!(shown.get_tracks().row_count(), 2);
    assert_eq!(shown.get_saved_count(), 1);
    assert_eq!(shown.get_alerts().row_count(), 1);
    assert_eq!(shown.invoke_dismiss("disk_almost_full".into()), -1);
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
    let page = page(&app);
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
fn the_meters_only_run_at_full_speed_with_the_focus() {
    let app = TestApp::new("page-meters");
    let page = page(&app);
    let levels = EngineEvent::AudioLevels {
        levels: vec![1.0, 1.0],
    };
    app.receive(every_event().remove(0));
    page.refresh();
    page.set_focused(false);
    page.receive(&levels);
    assert!(!page.timers.meters.running());
    let shown = Status::get(&page.ui).get_levels();
    assert_eq!(shown.row_data(0).expect("meter").fill, 1.0);
    page.set_focused(true);
    assert!(page.timers.meters.running());
    page.set_focused(false);
    page.receive(&levels);
    assert!(!page.timers.meters.running());
    page.receive(&EngineEvent::StateChanged {
        state: EngineState::Idle,
    });
    let stopped = shown.row_data(0).expect("meter");
    assert_eq!((stopped.fill, stopped.hold), (0.0, 0.0));
    page.set_focused(true);
    assert!(page.timers.meters.running());
    page.hide();
    page.step_meters();
    assert!(!page.timers.meters.running());
}

#[test]
fn the_meters_fall_slowly_only_when_windows_allows_motion() {
    let app = TestApp::new("page-meter-motion");
    let page = page(&app);
    app.receive(every_event().remove(0));
    page.refresh();
    page.set_focused(true);
    let levels = |level: f32| {
        page.receive(&EngineEvent::AudioLevels {
            levels: vec![level, level],
        });
        page.step_meters();
        let shown = Status::get(&page.ui).get_levels();
        shown.row_data(0).expect("meter").fill
    };
    assert_eq!(levels(1.0), 1.0);
    assert!(levels(0.1) > 0.7);
    Motion::get(&page.ui).set_allowed(false);
    assert_eq!(levels(1.0), 1.0);
    assert!((levels(0.1) - 2.0 / 3.0).abs() < 0.001);
}

#[test]
fn a_hidden_page_shows_what_it_missed_once_it_is_back() {
    let app = TestApp::new("page-hidden");
    let page = page(&app);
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
    let page = page(&app);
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
    let page = page(&app);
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
    let page = page(&app);
    let known = scene::FIRST_APPLICATION_COLOR as usize + APP_COLORS as usize;
    for theme in [Theme::Dark, Theme::Light] {
        window::apply_theme(&page.ui, theme);
        let colors = TrackPalette::get(&page.ui).get_colors();
        let different: HashSet<u32> = colors.iter().map(|color| color.as_argb_encoded()).collect();
        assert_eq!((colors.row_count(), different.len()), (known, known));
    }
}

#[test]
fn an_unreachable_folder_is_not_shown_as_an_empty_one() {
    let app = TestApp::new("page-unreachable");
    let page = page(&app);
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
        screen.after(0);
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
        screen.after(0);
        let card = (clip("clip.mp4", None), Thumbnail::Read(None));
        page.library_loaded(Ok(vec![card]), None);
        (screen.after(0), screen.after(1000))
    };
    let (placed, still) = draw(None);
    assert!(placed == still);
    let (arrived, settled) = draw(Some("clip.mp4"));
    assert!(arrived != settled);
    assert!(settled == still);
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
        screen.after(0);
        assert!(screen.after(40) != rest, "flash");
        assert!(screen.after(60) != rest, "fade");
        assert!(screen.after(1000) == rest, "rest");
    }
}

#[test]
fn a_thumbnail_is_read_or_left_empty() {
    let app = TestApp::new("page-thumbnail");
    let dir = Scratch::new("page-thumbnail-file");
    let file = dir.join("thumbnail.jpg");
    thumbnail_from_file(&app.video_clip("clip"), &file).expect("thumbnail");
    let clip = |thumbnail| clip("clip.mp4", thumbnail);
    let pixels = scene::thumbnail(&clip(Some(&file))).expect("pixels");
    assert!(pixels.width() > 0 && pixels.height() > 0);
    assert!(scene::thumbnail(&clip(None)).is_none());
    let missing = dir.join("missing.jpg");
    assert!(scene::thumbnail(&clip(Some(&missing))).is_none());
    std::fs::write(&file, b"not a picture").expect("write");
    assert!(scene::thumbnail(&clip(Some(&file))).is_none());
}

#[test]
fn a_screen_reader_can_give_the_focus_to_every_control() {
    let app = TestApp::new("page-screen-reader");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    for event in every_event() {
        receive(&app, &page, event);
    }
    let card = (clip("clip.mp4", None), Thumbnail::Read(None));
    page.library_loaded(Ok(vec![card]), None);
    screen.after(1000);

    let window = WindowInner::from_pub(page.ui.window());
    let read = read_below(&ItemRc::new_root(window.component()));
    let label = |item: &ItemRc| item.accessible_string_property(AccessibleStringProperty::Label);
    let with_role = |role| {
        read.iter()
            .filter(move |item| item.accessible_role() == role)
    };
    let stray: Vec<_> = with_role(AccessibleRole::None).map(label).collect();
    assert!(stray.is_empty(), "without a role: {stray:?}");

    let items = with_role(AccessibleRole::ListItem);
    assert_eq!(
        items.clone().count(),
        4,
        "two tracks, one alert and one clip"
    );
    for control in items.chain(with_role(AccessibleRole::Button)) {
        assert!(ask_focus(window, control), "{:?}", label(control));
    }
}

#[test]
fn a_screen_reader_stops_on_a_disabled_button_that_does_nothing() {
    let app = TestApp::new("page-disabled");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    screen.after(0);
    let window = WindowInner::from_pub(page.ui.window());
    let disabled = || {
        let mut read = read_below(&ItemRc::new_root(window.component())).into_iter();
        let text = |item: &ItemRc, what| item.accessible_string_property(what);
        read.find(|item| {
            item.accessible_role() == AccessibleRole::Button
                && text(item, AccessibleStringProperty::Enabled).is_some_and(|on| on == "false")
                && text(item, AccessibleStringProperty::Label)
                    .is_some_and(|label| label.contains("Alt+F10"))
        })
    };
    let save = disabled().expect("save is disabled without a replay");
    let saves = Rc::new(std::cell::Cell::new(0));
    let counted = saves.clone();
    Status::get(&page.ui).on_save(move || counted.set(counted.get() + 1));

    assert!(ask_focus(window, &save));
    let press = |key: Key| screen.send(WindowEvent::KeyPressed { text: key.into() });
    press(Key::Return);
    assert_eq!(saves.get(), 0);
    for _ in 0..40 {
        press(Key::Tab);
        assert!(!has_focus(window, &save), "Tab stops on a disabled button");
    }
}

#[test]
fn a_track_under_the_screen_reader_keeps_its_peak_until_it_leaves() {
    let app = TestApp::new("page-spoken-peak");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    receive(&app, &page, every_event().remove(0));
    let peak_is = |peak: &str| {
        let peaks: Vec<SharedString> = vec![peak.into(); 2];
        Status::get(&page.ui).set_spoken_peaks(slint::ModelRc::new(slint::VecModel::from(peaks)));
        screen.after(0);
    };
    let window = WindowInner::from_pub(page.ui.window());
    peak_is("-10 dB");
    let read = read_below(&ItemRc::new_root(window.component()));
    let row = |number: &str| {
        let label = |item: &&ItemRc| {
            let label = item.accessible_string_property(AccessibleStringProperty::Label);
            label.is_some_and(|label| label.starts_with(number))
        };
        read.iter().find(label).expect("row").clone()
    };
    let said = |row: &ItemRc| {
        let label = row.accessible_string_property(AccessibleStringProperty::Label);
        label.expect("label").to_string()
    };
    let (mix, microphone) = (row("01"), row("02"));
    assert!(said(&mix).contains("-10 dB"), "{}", said(&mix));

    assert!(ask_focus(window, &mix));
    peak_is("-20 dB");
    assert!(said(&mix).contains("-10 dB"), "{}", said(&mix));
    assert!(
        said(&microphone).contains("-20 dB"),
        "{}",
        said(&microphone)
    );

    assert!(ask_focus(window, &microphone));
    screen.after(0);
    assert!(said(&mix).contains("-20 dB"), "{}", said(&mix));

    let tracks = Status::get(&page.ui).get_tracks();
    let mut renamed = tracks.row_data(1).expect("microphone");
    renamed.title = "Discord".into();
    peak_is("-30 dB");
    tracks.set_row_data(1, renamed);
    screen.after(0);
    let other = said(&microphone);
    assert!(
        other.contains("Discord") && other.contains("-30 dB"),
        "{other}"
    );
}

fn page_with_sixty_tracks(app: &TestApp) -> (Rc<StatusPage>, Screen) {
    let (page, screen) = page_on_screen(app);
    page.ui.show().expect("show");
    let mut capture = every_event().remove(0);
    let EngineEvent::CaptureStarted { tracks, .. } = &mut capture else {
        panic!("capture expected");
    };
    *tracks = tracks.iter().cloned().cycle().take(60).collect();
    receive(app, &page, capture);
    screen.send(WindowEvent::WindowActiveChanged(true));
    screen.after(1000);
    (page, screen)
}

fn lines(window: &WindowInner) -> Vec<ItemRc> {
    read_below(&ItemRc::new_root(window.component()))
        .into_iter()
        .filter(|item| item.accessible_role() == AccessibleRole::ListItem)
        .collect()
}

#[test]
fn a_screen_reader_walks_through_a_list_longer_than_the_window() {
    let app = TestApp::new("page-walk");
    let (page, screen) = page_with_sixty_tracks(&app);
    let window = WindowInner::from_pub(page.ui.window());
    let lines = lines(window);
    assert_eq!(lines.len(), 60);
    let there_and_back = (0..60).chain((0..60).rev());
    for (step, line) in there_and_back.enumerate() {
        assert!(ask_focus(window, &lines[line]), "step {step}, line {line}");
        screen.after(20);
        assert!(
            is_whole(window, &lines[line]),
            "step {step}, line {line} is cut"
        );
    }
}

#[test]
fn a_track_out_of_view_does_not_pull_the_page_back() {
    let app = TestApp::new("page-return");
    let (page, screen) = page_with_sixty_tracks(&app);
    let top = screen.after(1000);
    let window = WindowInner::from_pub(page.ui.window());
    let track = lines(window).remove(0);
    let corner = track.map_to_window(track.geometry().origin);
    let position = LogicalPosition::new(corner.x + 300.0, corner.y + 4.0);
    let button = PointerEventButton::Left;
    let scroll = || {
        screen.send(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y: -900.0,
        });
        screen.send(WindowEvent::PointerExited);
        screen.after(1000)
    };
    let come_back = || {
        for active in [false, true] {
            screen.send(WindowEvent::WindowActiveChanged(active));
        }
        screen.after(1000)
    };

    screen.send(WindowEvent::PointerPressed { position, button });
    screen.send(WindowEvent::PointerReleased { position, button });
    assert!(!has_focus(window, &track), "the mouse focused the track");
    let scrolled = scroll();
    assert!(top != scrolled, "the tracks did not scroll");
    let size = page.ui.window().size().to_logical(1.0);
    screen.send(WindowEvent::Resized { size });
    assert!(scrolled == come_back(), "the page moved");

    screen.send(WindowEvent::KeyPressed {
        text: Key::Home.into(),
    });
    assert!(top == screen.after(1000), "the page lost its keys");
    assert!(ask_focus(window, &track));
    assert!(scroll() == come_back(), "the page moved back to the track");
}

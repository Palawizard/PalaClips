use std::rc::Rc;

use palaclips_app_core::settings::Theme;
use palaclips_app_core::testing::{Scratch, TestApp};
use palaclips_app_core::view::leave_guard::PendingChange;
use palaclips_engine::events::{
    EngineState, SaveOrigin, Severity, SourceMode, TrackDescriptor, TrackKind, TrackState,
};
use palaclips_engine::library::{ClipSummary, thumbnail_from_file};
use slint::language::ColorScheme;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::private_unstable_api::re_exports::WindowInner;
use slint::{ComponentHandle, Model};

use super::*;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn page(app: &TestApp) -> Rc<Page> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window))).expect("platform");
    let page = Page::new(&app.core).expect("page");
    page.ui().show().expect("show");
    page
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
        app.receive(event.clone());
        page.receive(AppEvent::Engine(event));
    }
    let shown = Status::get(page.ui());
    assert!(shown.get_replay().armed);
    assert_eq!(shown.get_tracks().row_count(), 2);
    assert_eq!(shown.get_saved_count(), 1);
    assert_eq!(shown.get_alerts().row_count(), 1);
    assert_eq!(shown.invoke_dismiss("disk_almost_full".into()), -1);
    assert_eq!(shown.get_alerts().row_count(), 0);

    let stopped = EngineEvent::StateChanged {
        state: EngineState::Idle,
    };
    app.receive(stopped.clone());
    page.receive(AppEvent::Engine(stopped));
    assert!(!Status::get(page.ui()).get_replay().armed);
}

#[test]
fn every_button_answers_even_without_an_engine() {
    let app = TestApp::new("page-buttons");
    let page = page(&app);
    let status = Status::get(page.ui());
    let actions: [&dyn Fn(); 4] = [
        &|| status.invoke_save(),
        &|| status.invoke_toggle_replay(),
        &|| status.invoke_finish_clip(),
        &|| status.invoke_toggle_recording(),
    ];
    for action in actions {
        status.set_action_error(SharedString::new());
        action();
        assert_ne!(status.get_action_error(), "");
    }
    status.invoke_toggle_performance();
    assert!(status.get_performance_open() && app.core.performance_open());
    status.invoke_open_clip("missing.mp4".into());

    let shell = Shell::get(page.ui());
    let shown = || View::ALL[shell.get_view() as usize];
    status.invoke_open_source();
    assert_eq!(shown(), View::Capture);
    status.invoke_open_audio();
    assert_eq!(shown(), View::Audio);
    for open_quality in [&|| status.invoke_open_replay_quality(), &|| {
        status.invoke_open_recording_quality()
    }] as [&dyn Fn(); 2]
    {
        shell.invoke_open_view(0);
        open_quality();
        assert_eq!(shown(), View::Settings);
    }
    shell.invoke_open_view(0);
    assert_eq!(shown(), View::ALL[0]);
}

#[test]
fn a_clip_opens_or_says_why_it_does_not() {
    let app = TestApp::new("page-clip");
    let page = page(&app);
    let (status, shell) = (Status::get(page.ui()), Shell::get(page.ui()));
    page.clip_found(Err(Localized::new("file_missing")));
    assert_ne!(status.get_notice(), "");
    assert_eq!(shell.get_view(), 0);
    page.notify(None);
    assert_eq!(status.get_notice(), "");
    page.clip_found(Ok("clip.mp4".into()));
    assert_eq!(View::ALL[shell.get_view() as usize], View::Gallery);
}

#[test]
fn the_window_follows_windows_until_a_theme_is_chosen() {
    let app = TestApp::new("page-theme");
    let page = page(&app);
    let ui = page.ui();
    let palette = crate::ui::Palette::get(ui);
    let windows = |scheme| {
        WindowInner::from_pub(ui.window())
            .context()
            .set_color_scheme(scheme);
    };
    window::apply_theme(ui, Theme::System);
    for scheme in [ColorScheme::Dark, ColorScheme::Light, ColorScheme::Dark] {
        windows(scheme);
        assert_eq!(palette.get_color_scheme(), scheme);
    }
    window::apply_theme(ui, Theme::Light);
    assert_eq!(palette.get_color_scheme(), ColorScheme::Light);
}

#[test]
fn unsaved_changes_keep_the_page_until_a_choice() {
    let app = TestApp::new("page-guard");
    let page = page(&app);
    let shell = Shell::get(page.ui());
    shell.invoke_open_view(1);
    let change = PendingChange {
        page: "nav.audio",
        restarts: false,
        recording: false,
    };
    page.state.borrow_mut().guard.set("audio", change);
    shell.invoke_open_view(0);
    assert!(shell.get_leave().open);
    assert_eq!(shell.get_view(), 1);
    assert!(!page.may_close());
    shell.invoke_stay();
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), 1);
    shell.invoke_open_view(0);
    shell.invoke_discard();
    assert_eq!(shell.get_view(), 0);
}

#[test]
fn the_meters_only_run_at_full_speed_with_the_focus() {
    let app = TestApp::new("page-meters");
    let page = page(&app);
    let levels = || {
        AppEvent::Engine(EngineEvent::AudioLevels {
            levels: vec![1.0, 1.0],
        })
    };
    app.receive(every_event().remove(0));
    page.refresh();
    page.set_focused(false);
    page.receive(levels());
    assert!(!page.timers.meters.running());
    let shown = Status::get(page.ui()).get_levels();
    assert_eq!(shown.row_data(0).expect("meter").fill, 1.0);
    page.set_focused(true);
    assert!(page.timers.meters.running());
    page.set_focused(false);
    page.receive(levels());
    assert!(!page.timers.meters.running());
    page.receive(AppEvent::Engine(EngineEvent::StateChanged {
        state: EngineState::Idle,
    }));
    let stopped = shown.row_data(0).expect("meter");
    assert_eq!((stopped.fill, stopped.hold), (0.0, 0.0));
    page.set_focused(true);
    assert!(page.timers.meters.running());
    Shell::get(page.ui()).invoke_open_view(1);
    page.step_meters();
    assert!(!page.timers.meters.running());
}

#[test]
fn an_unreachable_folder_is_not_shown_as_an_empty_one() {
    let app = TestApp::new("page-unreachable");
    let page = page(&app);
    page.library_loaded(Err(Localized::new("internal_error")), None);
    let status = Status::get(page.ui());
    assert_ne!(status.get_clips_error(), "");
    assert!(!status.get_clips_loaded());
    page.library_loaded(Ok(Vec::new()), None);
    assert_eq!(status.get_clips_error(), "");
    assert!(status.get_clips_loaded());
}

#[test]
fn a_thumbnail_is_read_or_left_empty() {
    let app = TestApp::new("page-thumbnail");
    let dir = Scratch::new("page-thumbnail-file");
    let file = dir.join("thumbnail.jpg");
    thumbnail_from_file(&app.video_clip("clip"), &file).expect("thumbnail");
    let clip = |thumbnail: Option<&std::path::Path>| ClipSummary {
        path: "clip.mp4".into(),
        game: String::new(),
        modified_ms: 0,
        size_bytes: 1,
        duration_secs: 1.0,
        tracks: Vec::new(),
        thumbnail: thumbnail.map(|path| path.to_string_lossy().into_owned()),
    };
    let pixels = status::thumbnail(&clip(Some(&file))).expect("pixels");
    assert!(pixels.width() > 0 && pixels.height() > 0);
    assert!(status::thumbnail(&clip(None)).is_none());
    assert!(status::thumbnail(&clip(Some(&dir.join("missing.jpg")))).is_none());
    std::fs::write(&file, b"not a picture").expect("write");
    assert!(status::thumbnail(&clip(Some(&file))).is_none());
}

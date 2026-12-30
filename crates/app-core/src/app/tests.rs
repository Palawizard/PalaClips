use super::*;
use crate::testing::{TestApp, capture_of};
use windows_capture::window::Window;

fn measured(microphone_ms: i32) -> palaclips_engine::Result<Calibration> {
    Ok(Calibration {
        tracks: Vec::new(),
        mix_ms: None,
        microphone_ms: Some(microphone_ms),
        game_ms: None,
        apps: Vec::new(),
    })
}

#[test]
fn the_captured_settings_are_those_the_engine_started_with() {
    let app = TestApp::new("core-captured");
    let started = app.core.config();
    app.core
        .update(|settings| settings.engine.video.fps = started.video.fps + 1)
        .expect("settings");
    app.receive(capture_of(started.clone(), &[]));
    assert_eq!(app.core.captured_config(), started);
}

#[test]
fn only_a_live_capture_is_followed_and_never_for_another_target() {
    let app = TestApp::new("core-followed");
    let config = app.core.config();
    let followed = |target: &CaptureTarget| {
        app.core.display_map(target);
        app.shell.followed().expect("asked")
    };
    assert_eq!(followed(&config.capture), (false, false));
    let mut started = capture_of(config.clone(), &[]);
    if let EngineEvent::CaptureStarted {
        captured_source, ..
    } = &mut started
    {
        let window = Window::from_raw_hwnd(std::ptr::null_mut());
        *captured_source = Some(ResolvedTarget::Window(window));
    }
    app.receive(started);
    let state = |state| {
        app.receive(EngineEvent::StateChanged { state });
    };
    state(EngineState::ReplayArmed);
    assert_eq!(followed(&config.capture), (true, true));
    let other = CaptureTarget::Window {
        exe_name: "other.exe".into(),
        title_hint: None,
    };
    assert_eq!(followed(&other), (true, false));
    state(EngineState::Idle);
    assert_eq!(followed(&config.capture), (false, true));
}

#[test]
fn a_calibration_is_kept_until_it_is_forgotten_and_a_failure_leaves_it() {
    let app = TestApp::new("calibration-kept");
    let kept = || app.core.last_calibration()?.microphone_ms;
    assert_eq!(kept(), None);
    app.calibrate(|| measured(-420)).expect("result");
    let error = app.calibrate(|| Err(EngineError::Stopped));
    assert_eq!(error.expect_err("refusal").code, "calibration_failed");
    assert_eq!(kept(), Some(-420));
    app.core.forget_calibration();
    assert_eq!(kept(), None);
}

#[test]
fn a_second_calibration_is_refused_and_the_first_one_goes_on() {
    let app = TestApp::new("calibration-twice");
    let first = app.calibrate(|| {
        assert!(app.core.is_calibrating());
        let second = app.calibrate(|| unreachable!("one at a time"));
        assert_eq!(second.expect_err("refusal").code, "calibration_failed");
        assert!(app.core.is_calibrating());
        measured(12)
    });
    assert_eq!(first.expect("result").microphone_ms, Some(12));
    assert!(!app.core.is_calibrating());
    app.calibrate(|| Err(EngineError::Stopped))
        .expect_err("refusal");
    assert!(!app.core.is_calibrating());
}

#[test]
fn a_failure_said_while_the_engine_stops_is_told_before_the_app_ends() {
    let app = TestApp::new("last-events");
    let (sender, events) = channel();
    app.core.hear(events).expect("heard");
    let engine = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        let said = sender.send(EngineEvent::Alert {
            severity: Severity::Error,
            text: Localized::new("clip_save_failed").with("reason", Localized::new("disk_full")),
            message: String::new(),
        });
        said.expect("said");
    });
    app.core.shutdown();
    engine.join().expect("engine");
    assert_eq!(app.shell.toasts().len(), 1);
}

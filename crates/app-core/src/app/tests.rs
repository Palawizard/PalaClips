use super::*;
use crate::testing::TestApp;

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

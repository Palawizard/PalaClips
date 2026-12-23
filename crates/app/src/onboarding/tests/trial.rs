use palaclips_app_core::AppEvent;
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::status::alert;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::events::{EngineEvent, SaveOrigin, Severity};
use slint::Model;

use super::*;
use crate::testing::is_enabled;

const SAVE: &str = "Sauvegarder maintenant";

fn saved(path: &str) -> EngineEvent {
    EngineEvent::ClipSaved {
        path: path.into(),
        duration_secs: 3.0,
        save_latency_ms: 10,
        thumbnail: None,
        origin: SaveOrigin::Replay,
    }
}

impl Opened {
    fn on_trial(app: &TestApp) -> Self {
        let opened = Self::at_question(app, Question::Hotkey);
        opened.back();
        opened.click_on(BUTTON, "C'est bon");
        opened.work_done();
        assert_eq!(opened.step_asked(), OnboardingStep::Trial);
        opened
    }

    fn engine_says(&self, app: &TestApp, event: EngineEvent) {
        app.receive(event.clone());
        self.receive(event);
        self.work_done();
    }
}

fn armed(name: &str) -> TestApp {
    let app = TestApp::new(name);
    app.start_engine();
    app.open_library();
    app.receive(state_changed(EngineState::ReplayArmed));
    app
}

fn failure(code: &'static str, reason: &str) -> EngineEvent {
    alert(
        Severity::Warning,
        Localized::new(code).with("reason", reason),
    )
}

fn buffered(seconds: f64) -> EngineEvent {
    EngineEvent::ReplayStats {
        buffered_secs: seconds,
        bytes: 1,
    }
}

// What the engine answers without a capture.
fn refused_to_save(event: &AppEvent) -> bool {
    matches!(event, AppEvent::Engine(EngineEvent::Alert { text, .. })
        if text.code == "clip_save_failed")
}

#[test]
fn a_trial_saves_a_clip_shows_it_and_opens_the_gallery() {
    let app = armed("trial-saved");
    app.core.resume_hotkeys();
    let opened = Opened::on_trial(&app);
    let shown = opened.wizard();
    opened.engine_says(&app, buffered(1.2));
    assert_eq!(
        shown.get_trial_said(),
        "Encore quelques secondes en mémoire…"
    );
    assert_eq!(shown.get_trial_progress(), "1 / 3 s");
    assert!(!is_enabled(&opened.item(BUTTON, SAVE)));
    opened.engine_says(&app, buffered(3.1));
    let press = "Appuie sur Alt+F10 pour sauvegarder les dernières secondes.";
    assert_eq!(shown.get_trial_said(), press);
    assert!(is_enabled(&opened.item(BUTTON, SAVE)));
    opened.item(BUTTON, "Terminer");

    let path = app.clip("essai");
    opened.engine_says(&app, saved(&path.display().to_string()));
    assert_eq!(shown.get_trial_said(), "Clip enregistré");
    assert_eq!(shown.get_trial_clip().row_count(), 1);
    opened.reach_every_control();
    opened.click_on(BUTTON, "Voir dans la galerie");
    opened.work_done();
    assert!(!app.core.onboarding_needed());
    let view = Shell::get(opened.page.ui()).get_view();
    assert_eq!(view, Place::Gallery);
}

#[test]
fn a_clip_the_library_does_not_know_yet_is_shown_once_it_does() {
    let app = armed("trial-late");
    let opened = Opened::on_trial(&app);
    let path = app.clip("late");
    std::fs::rename(&path, app.dir.join("kept")).expect("not there yet");
    opened.engine_says(&app, saved(&path.display().to_string()));
    let shown = opened.wizard();
    assert_eq!(shown.get_trial_said(), "Enregistrement du clip…");
    std::fs::rename(app.dir.join("kept"), &path).expect("there");
    let change = AppEvent::LibraryChanged(LibraryChange {
        removed: Vec::new(),
    });
    opened.page.receive(change);
    opened.work_done();
    assert_eq!(shown.get_trial_said(), "Clip enregistré");
}

#[test]
fn a_clip_is_asked_of_the_engine_and_the_button_waits_for_its_answer() {
    let app = armed("trial-button");
    app.receive(failure("clip_save_failed", "an older one"));
    let opened = Opened::on_trial(&app);
    let shown = opened.wizard();
    opened.engine_says(&app, buffered(9.0));
    assert_eq!(shown.get_trial_failure(), "");
    app.shell.clear();
    opened.click_on(BUTTON, SAVE);
    assert!(!is_enabled(&opened.item(BUTTON, SAVE)));
    opened.assert_focus(BUTTON, SAVE);
    app.shell.wait_for(refused_to_save);
    opened.engine_says(&app, failure("clip_save_failed", "disk full"));
    assert!(shown.get_trial_failure().contains("disk full"));
    assert!(is_enabled(&opened.item(BUTTON, SAVE)));
    opened.assert_focus(BUTTON, SAVE);
}

#[test]
fn a_clip_the_gallery_leaves_out_is_said_and_another_one_can_be_made() {
    let app = armed("trial-left-out");
    app.stop_watching();
    let opened = Opened::on_trial(&app);
    opened.engine_says(&app, buffered(9.0));
    app.shell.clear();
    opened.click_on(BUTTON, SAVE);
    app.shell.wait_for(refused_to_save);
    assert!(!is_enabled(&opened.item(BUTTON, SAVE)));
    let path = app.clip("unreadable");
    std::fs::write(&path, b"not a video").expect("write");
    opened.engine_says(&app, saved(&path.display().to_string()));
    let shown = opened.wizard();
    let told = opened.said(&app, "onboarding.test.unlisted");
    assert_eq!(shown.get_trial_said(), told);
    let reason = opened.said(&app, "messages.clip_not_indexed");
    let failure = shown.get_trial_failure();
    assert!(failure.contains(&reason), "{failure}");
    opened.click_on(BUTTON, "Réessayer");
    opened.assert_focus(BUTTON, SAVE);
    assert!(is_enabled(&opened.item(BUTTON, SAVE)));
    assert_eq!(shown.get_trial_failure(), "");
}

#[test]
fn a_gallery_that_can_be_read_again_takes_its_error_away() {
    let app = armed("trial-unreadable");
    let opened = Opened::on_trial(&app);
    let path = app.clip("essai");
    opened.engine_says(&app, saved(&path.display().to_string()));
    let trial = opened.page.onboarding().trial();
    trial.clips_read(Err(Localized::new("internal_error")));
    let shown = opened.wizard();
    assert_eq!(shown.get_trial_said(), "Clip enregistré");
    assert_ne!(shown.get_trial_error(), "");
    trial.library_changed();
    opened.work_done();
    assert_eq!(shown.get_trial_error(), "");
    assert_eq!(shown.get_trial_clip().row_count(), 1);
}

#[test]
fn a_replay_that_does_not_start_says_why_and_is_tried_again() {
    let app = TestApp::new("trial-refused");
    let opened = Opened::on_trial(&app);
    let shown = opened.wizard();
    assert_eq!(shown.get_trial_said(), "Le replay n'a pas démarré.");
    assert_ne!(shown.get_trial_error(), "");
    opened.click_on(BUTTON, "Réessayer");
    opened.item(BUTTON, "Réessayer");
    let reason = Localized::new("replay_arm_failed").with("reason", "no screen");
    opened.engine_says(&app, alert(Severity::Error, reason));
    assert!(shown.get_trial_failure().contains("no screen"));
    opened.click_on(BUTTON, "Terminer");
    assert!(!app.core.onboarding_needed());
    assert!(!shown.get_open());
    let view = Shell::get(opened.page.ui()).get_view();
    assert_eq!(view, Place::Status);
}

// The screen is not there: nothing of the machine is captured.
#[test]
fn trying_again_asks_the_engine_for_the_replay() {
    let app = TestApp::new("trial-again");
    let absent = CaptureTarget::Monitor {
        device_name: "absent".into(),
        monitor_path: None,
    };
    let saved = app.core.update(|settings| settings.engine.capture = absent);
    saved.expect("settings");
    let opened = Opened::on_trial(&app);
    app.start_engine();
    opened.click_on(BUTTON, "Réessayer");
    let shown = opened.wizard();
    assert_eq!(shown.get_trial_said(), "Le replay démarre…");
    assert_eq!(shown.get_trial_error(), "");
    app.shell.wait_for(|event| {
        matches!(event, AppEvent::Engine(EngineEvent::Alert { text, .. })
            if text.code == "replay_arm_failed")
    });
}

#[test]
fn a_shortcut_that_does_not_work_is_not_asked_for() {
    let app = armed("trial-no-keys");
    app.shell.take_shortcut("Alt+F10");
    app.core.resume_hotkeys();
    let opened = Opened::on_trial(&app);
    opened.engine_says(&app, buffered(9.0));
    let none = opened.said(&app, "onboarding.test.noKeys");
    assert_eq!(opened.wizard().get_trial_said(), none);
}

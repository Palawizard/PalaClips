use std::path::Path;

use palaclips_engine::Result;
use palaclips_engine::events::{EngineState, Localized, Severity};
use serde::Serialize;

use crate::hotkeys::HotkeyAction;
use crate::status::alert;
use crate::{AppCore, i18n};

const ACTION_FAILED: &str = "action_failed";
pub(crate) const CLIP_FAILED: &str = "clip_failed";
pub(crate) const CLIPS_FAILED: &str = "clips_failed";

// The alert outlives the page that knew which clip it was about.
pub(crate) fn about_clips(clips: &[String], error: &Localized) -> Localized {
    let Some((first, others)) = clips.split_first() else {
        return error.clone();
    };
    let name = Path::new(first).file_name();
    let name = name.map_or_else(|| first.clone(), |name| name.to_string_lossy().into_owned());
    let code = if others.is_empty() {
        CLIP_FAILED
    } else {
        CLIPS_FAILED
    };
    let told = Localized::new(code).with("clip", name);
    let told = if others.is_empty() {
        told
    } else {
        told.with("others", others.len())
    };
    told.with("reason", error)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Arm,
    Disarm,
    Save,
    FinishClip,
    StartRecording,
    StopRecording,
}

pub fn replay_toggle(state: EngineState) -> Action {
    if state == EngineState::Idle {
        Action::Arm
    } else {
        Action::Disarm
    }
}

pub fn recording_toggle(state: EngineState) -> Action {
    if state == EngineState::Recording {
        Action::StopRecording
    } else {
        Action::StartRecording
    }
}

pub fn of_hotkey(hotkey: HotkeyAction, state: EngineState) -> Action {
    match hotkey {
        HotkeyAction::SaveReplay => Action::Save,
        HotkeyAction::ToggleReplay => replay_toggle(state),
        HotkeyAction::ToggleRecording => recording_toggle(state),
    }
}

impl AppCore {
    pub fn run(&self, action: Action) -> Result<()> {
        let engine = self.engine()?;
        match action {
            Action::Arm => engine.arm(),
            Action::Disarm => engine.disarm(),
            Action::Save => engine.save_replay(),
            Action::FinishClip => engine.finish_clip(),
            Action::StartRecording => engine.start_recording(),
            Action::StopRecording => engine.stop_recording(),
        }?;
        self.clear_alert(ACTION_FAILED);
        Ok(())
    }

    // A shortcut and the tray have no page to answer on: their failures are announced.
    pub(crate) fn run_from_outside(&self, action: Action, name: impl Serialize) {
        let Err(error) = self.run(action) else {
            return;
        };
        tracing::warn!(%error, "action demandée hors de la fenêtre impossible");
        let text = Localized::new(ACTION_FAILED)
            .with("action", name)
            .with("reason", error.localized());
        self.toast("toast.actionFailed", &i18n::render(self.language(), &text));
        self.publish(alert(Severity::Warning, text));
    }

    // For what fails on a page that has no place to say it.
    pub fn keep_failure(&self, error: Localized) {
        self.publish(alert(Severity::Warning, error));
    }

    // For what ends after the window is closed, with no page left to say it.
    pub fn tell_without_a_window(&self, clips: &[String], error: &Localized) {
        let told = about_clips(clips, error);
        self.toast("toast.actionFailed", &i18n::render(self.language(), &told));
        self.publish(alert(Severity::Warning, told));
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::EngineError;

    use super::*;
    use crate::hotkeys;
    use crate::testing::TestApp;
    use crate::tray::TrayAction;

    #[test]
    fn a_button_does_the_opposite_of_what_runs() {
        for (state, replay, recording) in [
            (EngineState::Idle, Action::Arm, Action::StartRecording),
            (
                EngineState::ReplayArmed,
                Action::Disarm,
                Action::StartRecording,
            ),
            (
                EngineState::Recording,
                Action::Disarm,
                Action::StopRecording,
            ),
        ] {
            assert_eq!(replay_toggle(state), replay);
            assert_eq!(recording_toggle(state), recording);
        }
    }

    #[test]
    fn a_shortcut_starts_or_stops_depending_on_what_runs() {
        use EngineState::{Idle, Recording, ReplayArmed};
        for (hotkey, state, expected) in [
            (HotkeyAction::SaveReplay, Idle, Action::Save),
            (HotkeyAction::SaveReplay, Recording, Action::Save),
            (HotkeyAction::ToggleRecording, Idle, Action::StartRecording),
            (
                HotkeyAction::ToggleRecording,
                ReplayArmed,
                Action::StartRecording,
            ),
            (
                HotkeyAction::ToggleRecording,
                Recording,
                Action::StopRecording,
            ),
            (HotkeyAction::ToggleReplay, Idle, Action::Arm),
            (HotkeyAction::ToggleReplay, ReplayArmed, Action::Disarm),
        ] {
            assert_eq!(of_hotkey(hotkey, state), expected, "{hotkey:?} {state:?}");
        }
    }

    #[test]
    fn an_engine_stopped_twice_refuses_the_next_action() {
        let app = TestApp::with_engine("action-stopped");
        app.core.shutdown();
        app.core.shutdown();
        assert!(matches!(
            app.core.run(Action::Save),
            Err(EngineError::Stopped)
        ));
    }

    #[test]
    fn an_action_that_fails_from_a_shortcut_or_the_menu_is_announced() {
        let app = TestApp::new("action-failed");
        app.core.resume_hotkeys();
        app.core
            .run_hotkey(&hotkeys::parse("Alt+F10").expect("keys"));
        app.core.run_tray(TrayAction::Arm);
        let toasts = app.shell.toasts();
        assert_eq!(toasts.len(), 2);
        assert_eq!(
            toasts[0],
            (
                "Action impossible".to_owned(),
                "« Sauvegarder le replay » n'a pas marché : le moteur PalaClips est arrêté."
                    .to_owned()
            )
        );
        assert!(toasts[1].1.contains("Armer le replay"));
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].text.code, "action_failed");
    }

    #[test]
    fn what_fails_with_no_window_is_kept_for_the_status_page() {
        let app = TestApp::new("no-window");
        app.core
            .update(|settings| settings.feedback.toast = false)
            .expect("settings");
        app.core
            .tell_without_a_window(&[], &Localized::new("disk_full"));
        assert!(app.shell.toasts().is_empty());
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].text.code, "disk_full");
    }

    #[test]
    fn what_fails_on_a_clip_with_no_window_names_it_and_stays_beside_the_others() {
        let app = TestApp::with_engine("no-window-clip");
        let gone = Localized::new("clip_unknown");
        let clips = ["C:/clips/a.mp4", "C:/clips/b.mp4", "C:/clips/c.mp4"].map(String::from);
        app.core.tell_without_a_window(&clips[..1], &gone);
        app.core.tell_without_a_window(&clips[1..], &gone);
        app.core.tell_without_a_window(&clips[..1], &gone);
        let toasts = app.shell.toasts();
        assert_eq!(
            [toasts[0].1.as_str(), toasts[1].1.as_str()],
            [
                "a.mp4 : Ce clip n'est plus dans la bibliothèque.",
                "b.mp4 et 1 de plus : Ce clip n'est plus dans la bibliothèque."
            ]
        );
        let alerts = app.core.status().expect("status").alerts;
        let codes: Vec<_> = alerts.iter().map(|alert| alert.text.code).collect();
        assert_eq!(codes, [CLIPS_FAILED, CLIP_FAILED], "told twice, kept once");
        assert_eq!(alerts[1].message, toasts[0].1);
    }

    #[test]
    fn a_failure_kept_for_the_status_page_makes_no_toast() {
        let app = TestApp::with_engine("failure-kept");
        app.core.keep_failure(Localized::new("disk_full"));
        assert!(app.shell.toasts().is_empty());
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].text.code, "disk_full");
    }

    #[test]
    fn the_next_success_clears_the_failure_wherever_it_comes_from() {
        let app = TestApp::with_engine("action-succeeds");
        let failed = || {
            let alerts = app.core.status().expect("status").alerts;
            alerts.iter().any(|alert| alert.text.code == ACTION_FAILED)
        };
        app.core
            .publish(alert(Severity::Warning, Localized::new(ACTION_FAILED)));
        assert!(failed());
        app.core.run(Action::Save).expect("save");
        assert!(!failed());
    }
}

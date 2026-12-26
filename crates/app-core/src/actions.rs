use std::path::Path;

use palaclips_engine::events::{EngineState, Localized, Severity};
use palaclips_engine::{EngineError, Result};
use serde::Serialize;

use crate::hotkeys::HotkeyAction;
use crate::notice::Opens;
use crate::status::alert;
use crate::{AppCore, i18n};

const ACTION_FAILED: &str = "action_failed";
pub(crate) const CLIP_FAILED: &str = "clip_failed";
pub(crate) const CLIPS_FAILED: &str = "clips_failed";
pub(crate) const CLIP_INCOMPLETE: &str = "clip_incomplete";

// The alert outlives the page that knew which clip it was about.
pub(crate) fn about_clips(clips: &[String], error: &Localized) -> Localized {
    let Some((first, others)) = clips.split_first() else {
        return error.clone();
    };
    let code = if others.is_empty() {
        CLIP_FAILED
    } else {
        CLIPS_FAILED
    };
    let told = Localized::new(code).with("clip", file_name(first));
    let told = if others.is_empty() {
        told
    } else {
        told.with("others", others.len())
    };
    told.with("reason", error)
}

pub(crate) fn incomplete_clip(source: &str, reason: &Localized) -> Localized {
    Localized::new(CLIP_INCOMPLETE)
        .with("clip", file_name(source))
        .with("reason", reason)
}

pub(crate) fn file_name(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Arm,
    Disarm,
    EndReplay,
    Save,
    FinishClip,
    StartRecording,
    StopRecording,
}

impl Action {
    // Disarming would end the recording with it.
    pub fn refused(self, state: EngineState) -> Option<EngineError> {
        (self == Self::Disarm && state == EngineState::Recording)
            .then_some(EngineError::DisarmWhileRecording)
    }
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
        self.run_for(action, None)
    }

    pub(crate) fn run_for(&self, action: Action, game: Option<String>) -> Result<()> {
        let engine = self.engine()?;
        if let Some(refused) = action.refused(self.state()) {
            return Err(refused);
        }
        // Before the engine answers: its events do not say who disarmed the replay.
        if let Ok(mut passed) = self.passed.lock() {
            passed.ordered(action, game);
        }
        match action {
            Action::Arm => engine.arm(),
            Action::Disarm => engine.disarm(),
            Action::EndReplay => engine.end_replay(),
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
        self.answer_outside(self.run(action), name);
    }

    pub(crate) fn answer_outside(&self, done: Result<()>, name: impl Serialize) {
        let Err(error) = done else {
            return;
        };
        tracing::warn!(%error, "an action asked outside the window failed");
        let text = Localized::new(ACTION_FAILED)
            .with("action", name)
            .with("reason", error.localized());
        self.tell_failure("toast.actionFailed", i18n::render(self.language(), &text));
        self.publish(alert(Severity::Warning, text));
    }

    // For what fails on a page that has no place to say it.
    pub fn keep_failure(&self, error: Localized) {
        self.publish(alert(Severity::Warning, error));
    }

    // For what ends after the window is closed, with no page left to say it.
    pub fn tell_without_a_window(&self, clips: &[String], error: &Localized) {
        self.tell_ended(about_clips(clips, error), Opens::Status);
    }

    pub(crate) fn tell_ended(&self, told: Localized, opens: Opens) {
        self.tell_trouble(&told, opens);
        self.publish(alert(Severity::Warning, told));
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::chime::Sound;
    use palaclips_engine::events::EngineEvent;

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
    fn a_recording_keeps_the_replay_from_being_disarmed() {
        let app = TestApp::with_engine("disarm-recording");
        app.core.resume_hotkeys();
        app.receive(EngineEvent::StateChanged {
            state: EngineState::Recording,
        });
        assert!(matches!(
            app.core.run(Action::Disarm),
            Err(EngineError::DisarmWhileRecording)
        ));
        app.core
            .run_hotkey(&hotkeys::parse("Ctrl+Alt+F10").expect("keys"));
        let [(title, body)] = &app.shell.toasts()[..] else {
            panic!("{:?}", app.shell.toasts());
        };
        assert_eq!(title, "Action impossible");
        assert!(body.contains("arrête-le avant de désarmer"), "{body}");
        assert_eq!(app.core.state(), EngineState::Recording);
        for (action, state) in [
            (Action::Disarm, EngineState::ReplayArmed),
            (Action::EndReplay, EngineState::Recording),
            (Action::StopRecording, EngineState::Recording),
        ] {
            assert!(action.refused(state).is_none(), "{action:?}");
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
    fn what_fails_with_no_window_is_told_and_kept_for_the_status_page() {
        let app = TestApp::new("no-window");
        app.core
            .update(|settings| settings.feedback.toast = false)
            .expect("settings");
        app.core
            .tell_without_a_window(&[], &Localized::new("disk_full"));
        assert_eq!(app.shell.toasts().len(), 1, "only confirmations are off");
        assert_eq!(app.shell.sounds(), [Sound::Failed]);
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
        assert_eq!(
            i18n::render(i18n::Language::Fr, &alerts[1].text),
            toasts[0].1
        );
    }

    #[test]
    fn an_export_with_something_missing_is_not_announced_as_a_failure() {
        let app = TestApp::with_engine("no-window-incomplete");
        let missing = ["export_shorter", "export_starts_late"].map(|code| {
            incomplete_clip("C:/clips/a.mp4", &Localized::new(code).with("seconds", 2))
        });
        for told in &missing {
            app.core.tell_without_a_window(&[], told);
        }
        let toasts = app.shell.toasts();
        assert_eq!(toasts[0].0, "Vidéo incomplète");
        assert_eq!(
            toasts[0].1,
            "a.mp4 : L'extrait est plus court que demandé : le clip s'arrête 2 s avant la fin de la découpe."
        );
        let alerts = app.core.status().expect("status").alerts;
        let texts: Vec<_> = alerts.into_iter().map(|alert| alert.text).collect();
        assert_eq!(texts, missing, "one does not hide the other");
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

use crate::AppCore;
use crate::hotkeys::HotkeyAction;
use crate::i18n::{self, Language};
use crate::shell::TrayState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Save,
    Finish,
    Record,
    Arm,
    Disarm,
    Quit,
}

impl TrayAction {
    pub const ALL: [Self; 7] = [
        Self::Open,
        Self::Save,
        Self::Finish,
        Self::Record,
        Self::Arm,
        Self::Disarm,
        Self::Quit,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Save => "save",
            Self::Finish => "finish",
            Self::Record => "record",
            Self::Arm => "arm",
            Self::Disarm => "disarm",
            Self::Quit => "quit",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    fn label(self, language: Language, state: TrayState) -> String {
        let key = match self {
            Self::Open => "tray.open",
            Self::Save => "tray.save",
            Self::Finish => "tray.finish",
            Self::Record if state.recording => "tray.recordStop",
            Self::Record => "tray.recordStart",
            Self::Arm => "tray.arm",
            Self::Disarm => "tray.disarm",
            Self::Quit => "tray.quit",
        };
        i18n::text(language, key)
    }
}

pub fn menu(language: Language, state: TrayState) -> Vec<(TrayAction, String)> {
    TrayAction::ALL
        .into_iter()
        .filter(|action| *action != TrayAction::Finish || state.clip_in_progress)
        .map(|action| (action, action.label(language, state)))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRequest {
    Open,
    Quit,
}

impl AppCore {
    pub fn run_tray(&self, action: TrayAction) -> Option<WindowRequest> {
        let done = match action {
            TrayAction::Open => return Some(WindowRequest::Open),
            TrayAction::Quit => return Some(WindowRequest::Quit),
            TrayAction::Save => self.run(HotkeyAction::SaveReplay),
            TrayAction::Record => self.run(HotkeyAction::ToggleRecording),
            TrayAction::Finish => self.engine().and_then(|engine| engine.finish_clip()),
            TrayAction::Arm => self.engine().and_then(|engine| engine.arm()),
            TrayAction::Disarm => self.engine().and_then(|engine| engine.disarm()),
        };
        if let Err(error) = done {
            tracing::warn!(%error, "action du menu impossible");
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestApp;

    fn actions(state: TrayState) -> Vec<TrayAction> {
        menu(Language::Fr, state)
            .into_iter()
            .map(|(action, _)| action)
            .collect()
    }

    fn label(language: Language, state: TrayState, wanted: TrayAction) -> String {
        menu(language, state)
            .into_iter()
            .find(|(action, _)| *action == wanted)
            .map(|(_, label)| label)
            .expect("item")
    }

    #[test]
    fn finishing_a_clip_is_only_offered_while_one_is_in_progress() {
        assert!(!actions(TrayState::default()).contains(&TrayAction::Finish));
        let in_progress = TrayState {
            clip_in_progress: true,
            ..TrayState::default()
        };
        assert_eq!(actions(in_progress), TrayAction::ALL);
    }

    #[test]
    fn the_recording_item_says_what_it_will_do_in_the_chosen_language() {
        let recording = TrayState {
            recording: true,
            ..TrayState::default()
        };
        let idle = TrayState::default();
        let record = TrayAction::Record;
        assert_eq!(
            label(Language::Fr, idle, record),
            "Démarrer l'enregistrement"
        );
        assert_eq!(
            label(Language::Fr, recording, record),
            "Arrêter l'enregistrement"
        );
        assert_ne!(
            label(Language::En, idle, record),
            label(Language::Fr, idle, record)
        );
    }

    #[test]
    fn every_item_is_found_back_by_its_id() {
        for action in TrayAction::ALL {
            assert_eq!(TrayAction::from_id(action.id()), Some(action));
        }
        assert_eq!(TrayAction::from_id("other"), None);
    }

    #[test]
    fn only_opening_and_quitting_are_left_to_the_window() {
        let app = TestApp::new("tray-actions");
        for action in TrayAction::ALL {
            let expected = match action {
                TrayAction::Open => Some(WindowRequest::Open),
                TrayAction::Quit => Some(WindowRequest::Quit),
                _ => None,
            };
            assert_eq!(app.core.run_tray(action), expected);
        }
    }
}

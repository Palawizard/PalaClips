use std::sync::Arc;

use palaclips_engine::events::{EngineState, Localized};

use crate::AppCore;
use crate::actions::{Action, recording_toggle};
use crate::hotkeys::{HotkeyAction, Hotkeys};
use crate::i18n::{self, Language};
use crate::view::settings::quality::duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    OpenFolder,
    Save,
    Finish,
    Record,
    Arm,
    Disarm,
    Quit,
}

impl TrayAction {
    pub const ALL: [Self; 8] = [
        Self::Open,
        Self::OpenFolder,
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
            Self::OpenFolder => "folder",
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

    // None for what the window or the disk does, not the engine.
    fn order(self, engine: EngineState) -> Option<Action> {
        match self {
            Self::Save => Some(Action::Save),
            Self::Finish => Some(Action::FinishClip),
            Self::Record => Some(recording_toggle(engine)),
            Self::Arm => Some(Action::Arm),
            Self::Disarm => Some(Action::Disarm),
            Self::Open | Self::OpenFolder | Self::Quit => None,
        }
    }

    pub(crate) fn name(self, language: Language, engine: EngineState) -> String {
        let key = match self {
            Self::Open => "tray.open",
            Self::OpenFolder => "tray.folder",
            Self::Save => "tray.save",
            Self::Finish => "tray.finish",
            Self::Record if engine == EngineState::Recording => "tray.recordStop",
            Self::Record => "tray.recordStart",
            Self::Arm => "tray.arm",
            Self::Disarm => "tray.disarm",
            Self::Quit => "tray.quit",
        };
        i18n::text(language, key)
    }

    // Disarming would end the recording with it, and nothing is in memory until the capture runs.
    fn possible(self, engine: EngineState) -> bool {
        match self {
            Self::Save => engine != EngineState::Idle,
            Self::Disarm => engine != EngineState::Recording,
            _ => true,
        }
    }

    fn hotkey(self) -> Option<HotkeyAction> {
        match self {
            Self::Save => Some(HotkeyAction::SaveReplay),
            Self::Record => Some(HotkeyAction::ToggleRecording),
            Self::Arm | Self::Disarm => Some(HotkeyAction::ToggleReplay),
            Self::Open | Self::OpenFolder | Self::Finish | Self::Quit => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayLook {
    Disarmed,
    Armed,
    Recording,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEntry {
    Item {
        action: TrayAction,
        label: String,
        enabled: bool,
    },
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    pub look: TrayLook,
    pub tooltip: String,
    pub entries: Vec<TrayEntry>,
}

struct TrayState {
    engine: EngineState,
    clip_in_progress: bool,
    replay_secs: u32,
    hotkeys: Hotkeys,
}

impl TrayState {
    fn view(&self, language: Language) -> TrayView {
        let (look, says) = match self.engine {
            EngineState::Idle => (TrayLook::Disarmed, i18n::text(language, "tray.disarmed")),
            EngineState::ReplayArmed => {
                let length = duration(language, self.replay_secs);
                let says = i18n::phrase(language, "tray.armed", &[("duration", length.into())]);
                (TrayLook::Armed, says)
            }
            EngineState::Recording => (TrayLook::Recording, i18n::text(language, "tray.recording")),
        };
        TrayView {
            look,
            tooltip: format!("{}\n{says}", i18n::text(language, "app.name")),
            entries: self.entries(language),
        }
    }

    fn entries(&self, language: Language) -> Vec<TrayEntry> {
        let toggle = if self.engine == EngineState::Idle {
            TrayAction::Arm
        } else {
            TrayAction::Disarm
        };
        let mut capture = vec![TrayAction::Save];
        if self.clip_in_progress {
            capture.push(TrayAction::Finish);
        }
        capture.extend([TrayAction::Record, toggle]);
        let window = vec![TrayAction::Open, TrayAction::OpenFolder];
        let mut entries = Vec::new();
        for group in [window, capture, vec![TrayAction::Quit]] {
            if !entries.is_empty() {
                entries.push(TrayEntry::Separator);
            }
            entries.extend(group.into_iter().map(|action| self.item(language, action)));
        }
        entries
    }

    // Windows aligns on the right what follows a tab: https://learn.microsoft.com/windows/win32/menurc/about-menus#menu-shortcut-keys
    fn item(&self, language: Language, action: TrayAction) -> TrayEntry {
        let name = action.name(language, self.engine);
        let keys = action.hotkey().and_then(|hotkey| {
            let mut bindings = self.hotkeys.bindings().into_iter();
            bindings.find_map(|(bound, keys)| (bound == hotkey).then_some(keys))
        });
        TrayEntry::Item {
            action,
            label: match keys {
                Some(keys) => format!("{name}\t{}", i18n::shown_keys(language, keys)),
                None => name,
            },
            enabled: action.possible(self.engine),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRequest {
    Open,
    Quit,
}

impl AppCore {
    pub fn tray_view(&self) -> TrayView {
        let status = self.status().unwrap_or_default();
        let unavailable = self.unavailable_hotkeys().into_iter();
        TrayState {
            engine: status.state,
            clip_in_progress: status.clip_ends_at_ms.is_some(),
            replay_secs: self.config().replay.duration_secs,
            hotkeys: unavailable.fold(self.hotkeys_in_use(), |hotkeys, action| {
                hotkeys.with(action, None)
            }),
        }
        .view(self.language())
    }

    // The lock is kept until the shell has the view: two threads must not give theirs in the wrong order.
    pub(crate) fn refresh_tray(&self) {
        let Ok(mut shown) = self.tray.lock() else {
            return;
        };
        let view = self.tray_view();
        if shown.as_ref() != Some(&view) {
            self.shell.refresh_tray(&view);
            *shown = Some(view);
        }
    }

    pub fn run_tray(self: &Arc<Self>, action: TrayAction) -> Option<WindowRequest> {
        let state = self.state();
        if let Some(order) = action.order(state) {
            self.run_from_outside(order, action.name(self.language(), state));
        }
        match action {
            TrayAction::Open => return Some(WindowRequest::Open),
            TrayAction::Quit => return Some(WindowRequest::Quit),
            TrayAction::OpenFolder => self.open_folder_from_tray(),
            _ => {}
        }
        None
    }

    // Away from the thread of the windows: a disk that sleeps answers late.
    fn open_folder_from_tray(self: &Arc<Self>) {
        let core = Arc::clone(self);
        let opening = std::thread::Builder::new()
            .name("palaclips-folder".into())
            .spawn(move || {
                if let Err(error) = core.open_clips_dir() {
                    core.tell_without_a_window(&[], &error);
                }
            });
        if let Err(error) = opening {
            let error = Localized::new("explorer_failed").with("detail", error.to_string());
            self.tell_without_a_window(&[], &error);
        }
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::EngineEvent;

    use super::*;
    use crate::i18n::LanguageSetting;
    use crate::testing::{TestApp, wait_until};
    use EngineState::{Idle, Recording, ReplayArmed};

    fn tray(engine: EngineState) -> TrayState {
        TrayState {
            engine,
            clip_in_progress: false,
            replay_secs: 90,
            hotkeys: Hotkeys::default(),
        }
    }

    fn lines(state: &TrayState, language: Language) -> Vec<String> {
        let line = |entry| match entry {
            TrayEntry::Separator => "-".to_owned(),
            TrayEntry::Item { label, enabled, .. } => {
                format!("{}{label}", if enabled { "" } else { "x " })
            }
        };
        state.view(language).entries.into_iter().map(line).collect()
    }

    #[test]
    fn a_disarmed_replay_is_offered_to_be_armed_and_has_nothing_to_save() {
        assert_eq!(
            lines(&tray(Idle), Language::Fr),
            [
                "Ouvrir PalaClips",
                "Ouvrir le dossier des clips",
                "-",
                "x Sauvegarder le replay\tAlt+F10",
                "Démarrer l'enregistrement\tCtrl+Alt+F9",
                "Armer le replay\tCtrl+Alt+F10",
                "-",
                "Quitter",
            ]
        );
    }

    #[test]
    fn an_armed_replay_can_be_saved_and_disarmed() {
        let shown = lines(&tray(ReplayArmed), Language::En);
        assert_eq!(shown[3], "Save the replay\tAlt+F10");
        assert_eq!(shown[5], "Disarm the replay\tCtrl+Alt+F10");
    }

    #[test]
    fn a_recording_is_stopped_by_its_own_item_only() {
        let shown = lines(&tray(Recording), Language::Fr);
        assert_eq!(shown[3], "Sauvegarder le replay\tAlt+F10");
        assert_eq!(shown[4], "Arrêter l'enregistrement\tCtrl+Alt+F9");
        assert_eq!(shown[5], "x Désarmer le replay\tCtrl+Alt+F10");
    }

    #[test]
    fn finishing_a_clip_is_only_offered_while_one_is_in_progress() {
        let finish = "Terminer le clip maintenant".to_owned();
        let mut state = tray(ReplayArmed);
        assert!(!lines(&state, Language::Fr).contains(&finish));
        state.clip_in_progress = true;
        assert_eq!(lines(&state, Language::Fr)[4], finish);
    }

    #[test]
    fn the_icon_and_its_tooltip_say_what_runs() {
        for (engine, look, says) in [
            (Idle, TrayLook::Disarmed, "PalaClips\nReplay désarmé"),
            (
                ReplayArmed,
                TrayLook::Armed,
                "PalaClips\nReplay armé, 1 min 30 s",
            ),
            (
                Recording,
                TrayLook::Recording,
                "PalaClips\nEnregistrement en cours",
            ),
        ] {
            let view = tray(engine).view(Language::Fr);
            assert_eq!((view.look, view.tooltip.as_str()), (look, says));
        }
    }

    // https://learn.microsoft.com/windows/win32/api/shellapi/ns-shellapi-notifyicondataw
    #[test]
    fn no_tooltip_is_cut_by_windows() {
        for language in Language::ALL {
            for engine in [Idle, ReplayArmed, Recording] {
                let tooltip = tray(engine).view(language).tooltip;
                assert!(tooltip.encode_utf16().count() < 128, "{tooltip}");
            }
        }
    }

    #[test]
    fn every_item_is_found_back_by_its_id() {
        for action in TrayAction::ALL {
            assert_eq!(TrayAction::from_id(action.id()), Some(action));
        }
        assert_eq!(TrayAction::from_id("other"), None);
    }

    #[test]
    fn every_item_does_what_it_says() {
        use EngineState::{Idle, Recording, ReplayArmed};
        for state in [Idle, ReplayArmed, Recording] {
            let recording = if state == Recording {
                Action::StopRecording
            } else {
                Action::StartRecording
            };
            for (item, expected) in [
                (TrayAction::Save, Some(Action::Save)),
                (TrayAction::Finish, Some(Action::FinishClip)),
                (TrayAction::Record, Some(recording)),
                (TrayAction::Arm, Some(Action::Arm)),
                (TrayAction::Disarm, Some(Action::Disarm)),
                (TrayAction::Open, None),
                (TrayAction::OpenFolder, None),
                (TrayAction::Quit, None),
            ] {
                assert_eq!(item.order(state), expected, "{item:?} {state:?}");
            }
        }
    }

    #[test]
    fn only_opening_and_quitting_are_left_to_the_window() {
        let app = TestApp::new("tray-actions");
        for action in TrayAction::ALL {
            let expected = match action {
                TrayAction::OpenFolder => continue,
                TrayAction::Open => Some(WindowRequest::Open),
                TrayAction::Quit => Some(WindowRequest::Quit),
                _ => None,
            };
            assert_eq!(app.core.run_tray(action), expected);
        }
    }

    #[test]
    fn a_clips_folder_that_does_not_open_is_told() {
        let app = TestApp::new("tray-folder");
        app.clip("listed");
        app.core.open_library().expect("library");
        app.lose_clips_dir();
        app.core.open_clips_dir().expect_err("lost");
        assert_eq!(app.core.run_tray(TrayAction::OpenFolder), None);
        wait_until(|| !app.shell.toasts().is_empty());
    }

    #[test]
    fn the_tray_follows_the_state_the_length_the_shortcuts_and_the_language() {
        let app = TestApp::with_engine("tray-follows");
        let tooltip = || app.shell.trays().pop().expect("tray").tooltip;
        app.receive(EngineEvent::StateChanged { state: ReplayArmed });
        assert_eq!(tooltip(), "PalaClips\nReplay armé, 1 min");
        app.core
            .update(|settings| settings.engine.replay.duration_secs = 120)
            .expect("length");
        assert_eq!(tooltip(), "PalaClips\nReplay armé, 2 min");
        app.core
            .set_hotkey(HotkeyAction::SaveReplay, Some("Alt+F8".into()))
            .expect("shortcut");
        let labels = || format!("{:?}", app.shell.trays().pop().expect("tray").entries);
        assert!(labels().contains("Sauvegarder le replay\\tAlt+F8"));
        app.core
            .set_language(LanguageSetting::En)
            .expect("language");
        assert_eq!(tooltip(), "PalaClips\nReplay armed, 2 min");
        let drawn = app.shell.trays().len();
        app.receive(EngineEvent::StateChanged { state: ReplayArmed });
        assert_eq!(app.shell.trays().len(), drawn, "nothing changed");
    }

    #[test]
    fn a_shortcut_another_app_holds_is_not_shown() {
        let app = TestApp::new("tray-taken");
        app.shell.take_shortcut("Alt+F10");
        app.core.resume_hotkeys();
        let labels = format!("{:?}", app.shell.trays().pop().expect("tray").entries);
        assert!(!labels.contains("\\tAlt+F10"), "{labels}");
        assert!(labels.contains("\\tCtrl+Alt+F10"), "{labels}");
    }
}

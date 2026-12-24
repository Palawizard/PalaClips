use palaclips_engine::events::Localized;
use serde_json::json;

use crate::AppCore;
use crate::hotkeys::{HotkeyAction, Hotkeys, Modifiers};
use crate::i18n::{Language, phrase, render, shown_keys, text};

pub const ACTIONS: [HotkeyAction; 3] = [
    HotkeyAction::SaveReplay,
    HotkeyAction::ToggleReplay,
    HotkeyAction::ToggleRecording,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress {
    pub held: Modifiers,
    // The W3C name of the key, empty when it has none.
    pub code: String,
    pub repeated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    Nothing,
    GiveUp,
    // Tab still leads to the next control.
    MoveOn,
    Remove,
    Keys(String),
}

pub fn typed(press: &KeyPress) -> Typed {
    let alone = press.held == Modifiers::default();
    match press.code.as_str() {
        "Tab" => Typed::MoveOn,
        _ if press.repeated => Typed::Nothing,
        "" | "ControlLeft" | "ControlRight" | "AltLeft" | "AltRight" | "ShiftLeft"
        | "ShiftRight" | "SuperLeft" | "SuperRight" => Typed::Nothing,
        "Escape" if alone => Typed::GiveUp,
        "Backspace" | "Delete" if alone => Typed::Remove,
        code => Typed::Keys(combination(press.held, code)),
    }
}

fn combination(held: Modifiers, code: &str) -> String {
    let letter = code.strip_prefix("Key");
    let name = letter.or_else(|| code.strip_prefix("Digit"));
    let names = [
        (held.ctrl, "Ctrl"),
        (held.alt, "Alt"),
        (held.shift, "Shift"),
        (held.windows, "Super"),
        (true, name.unwrap_or(code)),
    ];
    let names = names.into_iter().filter(|(shown, _)| *shown);
    names.map(|(_, name)| name).collect::<Vec<_>>().join("+")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub hotkeys: Hotkeys,
    pub unavailable: Vec<HotkeyAction>,
    pub kept_from_games: Vec<HotkeyAction>,
}

impl Saved {
    pub fn read(core: &AppCore) -> Self {
        Self {
            hotkeys: core.hotkeys_in_use(),
            unavailable: core.unavailable_hotkeys(),
            kept_from_games: core.hotkeys_kept_from_games(),
        }
    }

    pub fn shortcut(&self, language: Language, action: HotkeyAction) -> Shortcut {
        let bindings = self.hotkeys.bindings();
        let keys = bindings.iter().find(|(other, _)| *other == action);
        let keys = keys.map(|(_, keys)| shown_keys(language, keys));
        let split = |keys: String| keys.split('+').map(str::to_owned).collect();
        Shortcut {
            keys: keys.map(split).unwrap_or_default(),
            taken: self.unavailable.contains(&action),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shortcut {
    // As they are written on a keyboard of the language.
    pub keys: Vec<String>,
    // Kept, but another app has it.
    pub taken: bool,
}

impl Shortcut {
    pub fn text(&self) -> String {
        self.keys.join("+")
    }

    // What can be pressed: none, or one that another app has, is not to be announced.
    pub fn working(&self) -> Option<String> {
        (!self.taken && !self.keys.is_empty()).then(|| self.text())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyField {
    pub name: String,
    pub label: String,
    pub keys: Vec<String>,
    pub help: String,
    pub error: String,
}

pub fn field(
    language: Language,
    saved: &Saved,
    action: HotkeyAction,
    listening: bool,
    refused: Option<&Localized>,
) -> HotkeyField {
    let name = render(language, &action.text());
    let shortcut = saved.shortcut(language, action);
    let joined = shortcut.text();
    let hint = if listening {
        "settings.hotkeys.listeningHint"
    } else {
        "settings.hotkeys.edit"
    };
    let told = if shortcut.keys.is_empty() {
        text(language, "settings.hotkeys.noneLower")
    } else {
        joined.clone()
    };
    let named = [
        ("action", json!(name)),
        ("keys", json!(told)),
        ("hint", json!(text(language, hint))),
    ];
    let help = if listening {
        text(language, "settings.hotkeys.listeningHelp")
    } else if saved.kept_from_games.contains(&action) {
        let named = [("keys", json!(joined))];
        phrase(language, "settings.hotkeys.gameKey", &named)
    } else {
        String::new()
    };
    let taken = shortcut
        .taken
        .then(|| text(language, "settings.hotkeys.unavailable"));
    let refused = refused.map(|refused| render(language, refused));
    HotkeyField {
        label: phrase(language, "settings.hotkeys.field", &named),
        name,
        keys: shortcut.keys,
        help,
        error: refused.or(taken).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkeys;
    use crate::testing::TestApp;

    const HELD: Modifiers = Modifiers {
        ctrl: true,
        alt: true,
        shift: true,
        windows: true,
    };

    fn press(held: Modifiers, code: &str) -> KeyPress {
        KeyPress {
            held,
            code: code.into(),
            repeated: false,
        }
    }

    fn alone(code: &str) -> Typed {
        typed(&press(Modifiers::default(), code))
    }

    #[test]
    fn a_key_is_kept_with_everything_held_down_with_it() {
        let keys = |held, code| typed(&press(held, code));
        assert_eq!(
            keys(HELD, "KeyS"),
            Typed::Keys("Ctrl+Alt+Shift+Super+S".into())
        );
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert_eq!(keys(ctrl, "Delete"), Typed::Keys("Ctrl+Delete".into()));
        assert_eq!(alone("F8"), Typed::Keys("F8".into()));
        for code in ["KeyS", "Digit1", "NumpadAdd"] {
            let Typed::Keys(keys) = keys(ctrl, code) else {
                panic!("{code} is not kept");
            };
            assert!(hotkeys::parse(&keys).is_ok(), "{keys}");
        }
    }

    #[test]
    fn some_keys_alone_end_the_typing_without_being_kept() {
        assert_eq!(alone("Escape"), Typed::GiveUp);
        assert_eq!(alone("Backspace"), Typed::Remove);
        assert_eq!(alone("Delete"), Typed::Remove);
        assert_eq!(alone("Tab"), Typed::MoveOn);
        assert_eq!(typed(&press(HELD, "Tab")), Typed::MoveOn);
    }

    #[test]
    fn a_modifier_or_a_key_still_down_is_waited_for() {
        for code in ["ControlLeft", "AltRight", "ShiftLeft", "SuperRight", ""] {
            assert_eq!(typed(&press(HELD, code)), Typed::Nothing, "{code}");
        }
        let held_down = KeyPress {
            repeated: true,
            ..press(Modifiers::default(), "Enter")
        };
        assert_eq!(typed(&held_down), Typed::Nothing);
    }

    fn save_replay(keys: Option<&str>) -> Saved {
        Saved {
            hotkeys: Hotkeys::default().with(HotkeyAction::SaveReplay, keys.map(Into::into)),
            unavailable: Vec::new(),
            kept_from_games: Vec::new(),
        }
    }

    #[test]
    fn a_field_says_its_action_its_keys_and_what_to_do() {
        let shown = |saved: &Saved, language, listening| {
            field(language, saved, HotkeyAction::SaveReplay, listening, None)
        };
        let saved = save_replay(Some("Ctrl+Shift+S"));
        let french = shown(&saved, Language::Fr, false);
        assert_eq!(french.keys, ["Ctrl", "Maj", "S"]);
        assert_eq!(french.label, "Sauvegarder le replay : Ctrl+Maj+S. Modifier");
        assert_eq!((french.help.as_str(), french.error.as_str()), ("", ""));
        let english = shown(&saved, Language::En, true);
        assert_eq!(english.keys, ["Ctrl", "Shift", "S"]);
        assert!(english.label.contains("Escape to cancel"));
        assert!(english.help.starts_with("If nothing shows up"));
        let none = shown(&save_replay(None), Language::Fr, false);
        assert!(none.keys.is_empty());
        assert!(none.label.contains("aucun raccourci"));
    }

    #[test]
    fn a_key_kept_from_the_games_and_a_shortcut_already_taken_are_told() {
        let action = HotkeyAction::SaveReplay;
        let mut saved = save_replay(Some("F8"));
        saved.kept_from_games = vec![action];
        saved.unavailable = vec![action];
        let shown = field(Language::Fr, &saved, action, false, None);
        assert!(shown.help.contains("F8 n'arrive pas"), "{}", shown.help);
        assert!(shown.error.starts_with("Déjà pris"), "{}", shown.error);
        let refused = Localized::new("hotkey_tab").with("keys", "Ctrl+Tab");
        let shown = field(Language::Fr, &saved, action, false, Some(&refused));
        assert!(shown.error.contains("Ctrl+Tab"), "{}", shown.error);
        let other = field(
            Language::Fr,
            &saved,
            HotkeyAction::ToggleReplay,
            false,
            None,
        );
        assert_eq!((other.help.as_str(), other.error.as_str()), ("", ""));
    }

    #[test]
    fn only_a_shortcut_that_works_is_announced_with_the_keys_of_the_language() {
        let action = HotkeyAction::SaveReplay;
        let working = |saved: &Saved, language| saved.shortcut(language, action).working();
        let mut saved = save_replay(Some("Ctrl+Shift+S"));
        assert_eq!(working(&saved, Language::Fr).as_deref(), Some("Ctrl+Maj+S"));
        assert_eq!(
            working(&saved, Language::En).as_deref(),
            Some("Ctrl+Shift+S")
        );
        saved.unavailable = vec![action];
        assert_eq!(working(&saved, Language::Fr), None);
        assert_eq!(saved.shortcut(Language::Fr, action).text(), "Ctrl+Maj+S");
        assert_eq!(working(&save_replay(None), Language::Fr), None);
    }

    #[test]
    fn what_is_saved_is_read_from_the_app() {
        let app = TestApp::new("hotkeys-read");
        app.core
            .set_hotkeys(&save_replay(Some("F8")).hotkeys)
            .expect("set");
        app.shell.take_shortcut("Ctrl+Alt+F9");
        app.core.resume_hotkeys();
        let saved = Saved::read(&app.core);
        assert_eq!(saved.kept_from_games, [HotkeyAction::SaveReplay]);
        assert_eq!(saved.unavailable, [HotkeyAction::ToggleRecording]);
        let working = |action| saved.shortcut(Language::Fr, action).working();
        assert_eq!(working(HotkeyAction::SaveReplay).as_deref(), Some("F8"));
        assert_eq!(working(HotkeyAction::ToggleRecording), None);
        for action in ACTIONS {
            assert!(!saved.shortcut(Language::Fr, action).keys.is_empty());
        }
    }
}

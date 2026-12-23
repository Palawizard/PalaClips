use palaclips_app_core::hotkeys::{HotkeyAction, Hotkeys, Modifiers};
use palaclips_app_core::view::settings::hotkeys::KeyPress;
use slint::platform::{Key, WindowEvent};

use super::*;
use crate::ui::HotkeysSettings;

const SAVE: &str = "Sauvegarder le replay";
const ARM: &str = "Armer ou désarmer";
const DEFAULTS: [&str; 3] = ["Alt+F10", "Ctrl+Alt+F10", "Ctrl+Alt+F9"];
const NONE: Modifiers = Modifiers {
    ctrl: false,
    alt: false,
    shift: false,
    windows: false,
};
const CTRL_SHIFT: Modifiers = Modifiers {
    ctrl: true,
    shift: true,
    ..NONE
};

impl Opened {
    fn on_hotkeys(app: &TestApp) -> Self {
        app.core.resume_hotkeys();
        let opened = Self::on_settings(app, Section::Hotkeys);
        assert_eq!(app.shell.registered(), DEFAULTS);
        opened
    }

    // As the window does it: the page only receives what the section left.
    fn strike(&self, held: Modifiers, code: &str, text: Key) {
        let press = KeyPress {
            held,
            code: code.into(),
            repeated: false,
        };
        if !self.page.settings().hotkeys().takes(&press) {
            self.press(text);
        }
        self.settle();
    }

    fn listen(&self, app: &TestApp, field: &str) {
        self.click_on(AccessibleRole::Button, field);
        assert!(self.told(field).contains("Échap pour annuler"));
        assert!(app.shell.registered().is_empty());
    }

    fn told(&self, field: &str) -> String {
        label(&self.item(AccessibleRole::Button, field))
    }

    fn error(&self, index: usize) -> String {
        let rows = HotkeysSettings::get(self.page.ui()).get_rows();
        rows.row_data(index).expect("row").error.into()
    }
}

#[test]
fn a_shortcut_is_typed_on_its_field_and_used_at_once() {
    let app = TestApp::new("hotkeys-typed");
    let opened = Opened::on_hotkeys(&app);
    assert_eq!(
        opened.told(SAVE),
        "Sauvegarder le replay : Alt+F10. Modifier"
    );
    opened.listen(&app, SAVE);
    opened.strike(CTRL_SHIFT, "ShiftLeft", Key::Shift);
    assert!(app.shell.registered().is_empty());
    opened.strike(CTRL_SHIFT, "KeyS", Key::Return);
    assert_eq!(
        app.shell.registered(),
        ["Ctrl+Shift+S", DEFAULTS[1], DEFAULTS[2]]
    );
    let saved = app.core.hotkeys().save_replay;
    assert_eq!(saved.as_deref(), Some("Ctrl+Shift+S"));
    assert_eq!(
        opened.told(SAVE),
        "Sauvegarder le replay : Ctrl+Maj+S. Modifier"
    );
    opened.assert_focus(AccessibleRole::Button, SAVE);
    opened.strike(CTRL_SHIFT, "KeyT", Key::Escape);
    assert_eq!(app.core.hotkeys().save_replay, saved, "not typed any more");
}

#[test]
fn a_shortcut_is_removed_with_the_keyboard_alone() {
    let app = TestApp::new("hotkeys-removed");
    let opened = Opened::on_hotkeys(&app);
    let field = opened.item(AccessibleRole::Button, SAVE);
    assert!(crate::testing::ask_focus(opened.window(), &field));
    opened.press(Key::Return);
    assert!(app.shell.registered().is_empty());
    opened.strike(NONE, "Backspace", Key::Backspace);
    assert_eq!(app.core.hotkeys().save_replay, None);
    assert_eq!(app.shell.registered(), DEFAULTS[1..]);
    assert!(opened.told(SAVE).contains("aucun raccourci"));
}

#[test]
fn the_shortcuts_come_back_however_the_typing_is_left() {
    let app = TestApp::new("hotkeys-left");
    let opened = Opened::on_hotkeys(&app);
    let shell = Shell::get(opened.page.ui());
    type Leave<'a> = Box<dyn Fn() + 'a>;
    let ways: [(&str, Leave); 6] = [
        (
            "Escape",
            Box::new(|| opened.strike(NONE, "Escape", Key::Escape)),
        ),
        ("Tab", Box::new(|| opened.strike(NONE, "Tab", Key::Tab))),
        (
            "another section",
            Box::new(|| {
                opened.choose_section(Section::Storage);
                opened.work_done();
                opened.choose_section(Section::Hotkeys);
            }),
        ),
        (
            "another page",
            Box::new(|| {
                shell.invoke_open_view(Place::Audio);
                shell.invoke_open_view(Place::Settings);
            }),
        ),
        (
            "another app",
            Box::new(|| {
                opened.screen.send(WindowEvent::WindowActiveChanged(false));
                opened.settle();
                opened.screen.send(WindowEvent::WindowActiveChanged(true));
            }),
        ),
        ("the window", Box::new(|| opened.page.settings().close())),
    ];
    for (way, leave) in ways {
        opened.listen(&app, SAVE);
        leave();
        opened.settle();
        assert_eq!(app.shell.registered(), DEFAULTS, "{way}");
        assert!(opened.told(SAVE).ends_with("Modifier"), "{way}");
        assert_eq!(app.core.hotkeys(), Hotkeys::default(), "{way}");
    }
}

#[test]
fn tab_leads_to_the_next_shortcut_and_the_focus_takes_the_typing_with_it() {
    let app = TestApp::new("hotkeys-focus");
    let opened = Opened::on_hotkeys(&app);
    opened.listen(&app, SAVE);
    opened.strike(NONE, "Tab", Key::Tab);
    opened.assert_focus(AccessibleRole::Button, ARM);
    opened.listen(&app, SAVE);
    opened.listen(&app, ARM);
    assert!(opened.told(SAVE).ends_with("Modifier"));
    opened.strike(NONE, "F8", Key::F8);
    assert_eq!(app.core.hotkeys().toggle_replay.as_deref(), Some("F8"));
    assert_eq!(app.core.hotkeys().save_replay.as_deref(), Some("Alt+F10"));
}

#[test]
fn a_refused_shortcut_says_why_under_its_field_until_the_next_try() {
    let app = TestApp::new("hotkeys-refused");
    let opened = Opened::on_hotkeys(&app);
    app.shell.take_shortcut("Ctrl+Shift+S");
    for (held, code, told) in [
        (NONE, "KeyG", "ajoute Ctrl, Alt ou Maj"),
        (CTRL_SHIFT, "KeyS", "déjà pris par une autre application"),
    ] {
        opened.listen(&app, ARM);
        assert_eq!(opened.error(1), "");
        opened.strike(held, code, Key::Return);
        assert!(opened.error(1).contains(told), "{}", opened.error(1));
        assert_eq!(opened.error(0), "");
        assert_eq!(app.shell.registered(), DEFAULTS);
        assert_eq!(app.core.hotkeys(), Hotkeys::default());
    }
    opened.choose_section(Section::Storage);
    opened.choose_section(Section::Hotkeys);
    assert_eq!(opened.error(1), "");
}

#[test]
fn a_conflict_with_another_application_is_shown() {
    let app = TestApp::new("hotkeys-conflict");
    let opened = Opened::on_hotkeys(&app);
    let texts = |start: &str| {
        let texts = opened.items(AccessibleRole::Text).into_iter();
        texts.filter(|text| label(text).starts_with(start)).count()
    };
    assert_eq!(texts("Aucun conflit"), 1);
    app.shell.take_shortcut("Alt+F10");
    opened.listen(&app, SAVE);
    opened.strike(NONE, "Escape", Key::Escape);
    assert_eq!((texts("Aucun conflit"), texts("Conflit détecté")), (0, 1));
    assert!(opened.error(0).starts_with("Déjà pris"));
}

#[test]
fn a_shortcut_is_changed_while_another_one_is_in_conflict() {
    let app = TestApp::new("hotkeys-other-conflict");
    let opened = Opened::on_hotkeys(&app);
    app.shell.take_shortcut("Alt+F10");
    app.core.resume_hotkeys();
    opened.listen(&app, ARM);
    opened.strike(CTRL_SHIFT, "KeyS", Key::Return);
    assert_eq!(opened.error(1), "");
    assert!(opened.error(0).starts_with("Déjà pris"));
    let hotkeys = app.core.hotkeys();
    assert_eq!(hotkeys.toggle_replay.as_deref(), Some("Ctrl+Shift+S"));
    assert_eq!(hotkeys.save_replay.as_deref(), Some("Alt+F10"));
}

#[test]
fn every_shortcut_can_be_reached_in_a_small_window() {
    let app = TestApp::new("hotkeys-reach");
    let alone = Hotkeys::default().with(HotkeyAction::SaveReplay, Some("F8".into()));
    app.core.set_hotkeys(&alone).expect("a long help");
    let opened = Opened::on_settings(&app, Section::Hotkeys);
    opened.resize(900, 600);
    assert!(opened.reach_every_control() >= 9);
    opened.assert_every_language_fits(&app);
}

#[test]
fn saved_shortcuts_that_became_invalid_show_and_change_the_ones_in_use() {
    let app = TestApp::new("hotkeys-became-invalid");
    let invalid = Hotkeys {
        save_replay: Some("G".to_owned()),
        toggle_replay: Some("H".to_owned()),
        toggle_recording: None,
    };
    app.core
        .update(|settings| settings.hotkeys = invalid)
        .expect("settings");
    let opened = Opened::on_hotkeys(&app);
    assert!(opened.told(SAVE).contains("Alt+F10"));
    opened.listen(&app, SAVE);
    opened.strike(CTRL_SHIFT, "KeyS", Key::Shift);
    assert_eq!(opened.error(0), "");
    assert_eq!(
        app.shell.registered(),
        ["Ctrl+Shift+S", DEFAULTS[1], DEFAULTS[2]]
    );
}

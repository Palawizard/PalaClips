use palaclips_app_core::view::steps::Step;
use slint::SharedString;
use slint::language::KeyEvent;
use slint::platform::Key;

pub fn is(event: &KeyEvent, key: Key) -> bool {
    event.text == SharedString::from(key)
}

pub fn arrow(event: &KeyEvent) -> Option<Step> {
    let steps = [
        (Key::LeftArrow, Step::Left),
        (Key::RightArrow, Step::Right),
        (Key::UpArrow, Step::Up),
        (Key::DownArrow, Step::Down),
    ];
    let found = steps.into_iter().find(|(key, _)| is(event, *key));
    found.map(|(_, step)| step)
}

#[cfg(test)]
pub mod help {
    use palaclips_app_core::i18n::{Language, text};

    use super::*;

    // The keys as the help of the app writes them, one press each.
    pub fn presses(keys: &str) -> Vec<KeyEvent> {
        let shown = text(Language::En, keys);
        let (held, keys) = shown.rsplit_once('+').unwrap_or(("", &shown));
        let names = match keys {
            "Arrows" => vec!["Left", "Right", "Up", "Down"],
            _ => keys.trim_end_matches(" arrows").split(" and ").collect(),
        };
        let press = |name: &str| {
            let mut event = KeyEvent::default();
            event.text = pressed(name);
            event.modifiers.control = held == "Ctrl";
            event.modifiers.shift = held == "Shift";
            assert!(["", "Ctrl", "Shift"].contains(&held), "{shown}");
            event
        };
        names.into_iter().map(press).collect()
    }

    fn pressed(name: &str) -> SharedString {
        let key = match name {
            "Left" => Key::LeftArrow,
            "Right" => Key::RightArrow,
            "Up" => Key::UpArrow,
            "Down" => Key::DownArrow,
            "Page Up" => Key::PageUp,
            "Page Down" => Key::PageDown,
            "Home" => Key::Home,
            "End" => Key::End,
            "Enter" => Key::Return,
            "Del" => Key::Delete,
            "Esc" => Key::Escape,
            "F2" => Key::F2,
            "F10" => Key::F10,
            "Space" => return " ".into(),
            "Comma" => return ",".into(),
            "Period" => return ".".into(),
            letter if letter.len() == 1 => return letter.to_lowercase().into(),
            other => panic!("key of the help that no test can press: {other}"),
        };
        key.into()
    }
}

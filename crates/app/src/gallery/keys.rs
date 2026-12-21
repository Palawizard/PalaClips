use palaclips_app_core::view::gallery::Step;
use palaclips_app_core::view::menu::CardAction;
use palaclips_app_core::view::selection::Pick;
use slint::language::KeyEvent;
use slint::platform::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Alone,
    Extend,
    KeepSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Go(Step, Move),
    Act(CardAction),
    SelectAll,
    Unselect,
}

pub fn command(event: &KeyEvent) -> Option<Command> {
    let held = &event.modifiers;
    if held.alt || held.meta {
        return None;
    }
    let pressed = |key: Key| event.text == slint::SharedString::from(key);
    let steps = [
        (Key::LeftArrow, Step::Left),
        (Key::RightArrow, Step::Right),
        (Key::UpArrow, Step::Up),
        (Key::DownArrow, Step::Down),
    ];
    if let Some((_, step)) = steps.into_iter().find(|(key, _)| pressed(*key)) {
        let how = match Pick::held(held.shift, held.control) {
            Pick::Range => Move::Extend,
            Pick::Toggle => Move::KeepSelection,
            Pick::Alone => Move::Alone,
        };
        return Some(Command::Go(step, how));
    }
    let letter = event.text.to_lowercase();
    match (letter.as_str(), held.control) {
        ("a", true) => Some(Command::SelectAll),
        ("c", true) => Some(Command::Act(CardAction::Copy)),
        (" ", true) => Some(Command::Act(CardAction::Select)),
        ("f", false) => Some(Command::Act(CardAction::Favorite)),
        _ if held.control || held.shift => None,
        _ if pressed(Key::F2) => Some(Command::Act(CardAction::Rename)),
        _ if pressed(Key::Delete) => Some(Command::Act(CardAction::Trash)),
        _ if pressed(Key::Escape) => Some(Command::Unselect),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use slint::SharedString;

    use super::*;

    fn command_of(text: impl Into<SharedString>, held: &str) -> Option<Command> {
        let mut event = KeyEvent::default();
        event.text = text.into();
        event.modifiers.control = held.contains("ctrl");
        event.modifiers.shift = held.contains("shift");
        event.modifiers.alt = held.contains("alt");
        event.modifiers.meta = held.contains("meta");
        command(&event)
    }

    #[test]
    fn every_key_does_what_the_help_says() {
        let act = |action| Some(Command::Act(action));
        for (text, held, expected) in [
            (SharedString::from("f"), "", act(CardAction::Favorite)),
            ("F".into(), "shift", act(CardAction::Favorite)),
            (Key::F2.into(), "", act(CardAction::Rename)),
            (Key::Delete.into(), "", act(CardAction::Trash)),
            ("c".into(), "ctrl", act(CardAction::Copy)),
            (" ".into(), "ctrl", act(CardAction::Select)),
            ("a".into(), "ctrl", Some(Command::SelectAll)),
            (Key::Escape.into(), "", Some(Command::Unselect)),
        ] {
            assert_eq!(command_of(text.clone(), held), expected, "{held} {text:?}");
        }
        for (held, how) in [
            ("", Move::Alone),
            ("shift", Move::Extend),
            ("ctrl", Move::KeepSelection),
            ("ctrl shift", Move::Extend),
        ] {
            let expected = Some(Command::Go(Step::Down, how));
            assert_eq!(command_of(Key::DownArrow, held), expected, "{held}");
        }
    }

    #[test]
    fn other_keys_are_left_to_the_page() {
        for (text, held) in [
            (SharedString::from("a"), ""),
            ("c".into(), ""),
            (" ".into(), ""),
            ("f".into(), "ctrl"),
            ("f".into(), "alt"),
            (Key::Delete.into(), "shift"),
            (Key::LeftArrow.into(), "alt"),
            (Key::RightArrow.into(), "meta"),
        ] {
            assert_eq!(command_of(text.clone(), held), None, "{held} {text:?}");
        }
    }
}

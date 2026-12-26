use palaclips_app_core::view::gallery::state::Move;
use palaclips_app_core::view::menu::CardAction;
use palaclips_app_core::view::selection::Pick;
use palaclips_app_core::view::steps::Step;
use slint::language::KeyEvent;
use slint::platform::Key;

use crate::keys::{arrow, is};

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
    let pressed = |key: Key| is(event, key);
    if let Some(step) = arrow(event) {
        let how = match Pick::held(held.shift, held.control) {
            Pick::Range => Move::Extend,
            Pick::Toggle => Move::KeepSelection,
            Pick::Only | Pick::None => Move::Alone,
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
    use palaclips_app_core::view::menu::GALLERY_HELP;
    use slint::SharedString;

    use super::*;
    use crate::keys::help;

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
    fn every_key_of_the_help_does_what_it_says() {
        for (keys, label) in GALLERY_HELP {
            for event in help::presses(keys) {
                let act = |action| Some(Command::Act(action));
                let go = |how| arrow(&event).map(|step| Command::Go(step, how));
                let expected = match label {
                    "shortcuts.move" => go(Move::Alone),
                    "shortcuts.selectRange" => go(Move::Extend),
                    "shortcuts.favorite" => act(CardAction::Favorite),
                    "shortcuts.rename" => act(CardAction::Rename),
                    "shortcuts.copy" => act(CardAction::Copy),
                    "shortcuts.trash" => act(CardAction::Trash),
                    "shortcuts.select" => act(CardAction::Select),
                    "shortcuts.selectAll" => Some(Command::SelectAll),
                    "shortcuts.clearSelection" => Some(Command::Unselect),
                    // The card takes these two itself.
                    "shortcuts.open" | "shortcuts.menu" => {
                        assert_eq!(command(&event), None, "{label}");
                        continue;
                    }
                    other => panic!("line of the help without its key: {other}"),
                };
                assert!(expected.is_some(), "{label}");
                assert_eq!(command(&event), expected, "{label}");
            }
        }
    }

    #[test]
    fn each_key_of_the_gallery_has_its_command() {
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

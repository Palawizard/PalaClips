use palaclips_app_core::view::cut::CutEdge;
use slint::language::KeyEvent;
use slint::platform::Key;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Toggle,
    Seconds(f64),
    Frames(f64),
    GoTo(CutEdge),
    Cut(CutEdge),
    Sound,
    Louder(f32),
    Fullscreen,
    Export,
    Copy,
    Trash,
    Beside(i32),
    Back,
}

const FURTHER: f64 = 5.0;
const LOUDER: f32 = 5.0;

pub fn command(event: &KeyEvent) -> Option<Command> {
    let held = event.modifiers;
    if held.alt || held.meta {
        return None;
    }
    let is = |key: Key| crate::keys::is(event, key);
    let seek = if held.shift { FURTHER } else { 1.0 };
    let command = match event.text.to_lowercase().as_str() {
        "c" if held.control => Command::Copy,
        _ if held.control => return None,
        " " => Command::Toggle,
        "," => Command::Frames(-1.0),
        "." => Command::Frames(1.0),
        "i" => Command::Cut(CutEdge::Start),
        "o" => Command::Cut(CutEdge::End),
        "f" => Command::Fullscreen,
        "m" => Command::Sound,
        "e" => Command::Export,
        _ if is(Key::LeftArrow) => Command::Seconds(-seek),
        _ if is(Key::RightArrow) => Command::Seconds(seek),
        _ if is(Key::UpArrow) => Command::Louder(LOUDER),
        _ if is(Key::DownArrow) => Command::Louder(-LOUDER),
        _ if is(Key::Home) => Command::GoTo(CutEdge::Start),
        _ if is(Key::End) => Command::GoTo(CutEdge::End),
        _ if is(Key::PageUp) => Command::Beside(-1),
        _ if is(Key::PageDown) => Command::Beside(1),
        _ if is(Key::Delete) && !held.shift => Command::Trash,
        _ if is(Key::Escape) => Command::Back,
        _ => return None,
    };
    let goes_on = matches!(
        command,
        Command::Seconds(_)
            | Command::Frames(_)
            | Command::Louder(_)
            | Command::GoTo(_)
            | Command::Cut(_)
    );
    (goes_on || !event.repeat).then_some(command)
}

// Someone who moves a handle or a slider with the keyboard does not mean the clip.
pub fn stays_on_a_slider(event: &KeyEvent) -> bool {
    matches!(
        command(event),
        Some(Command::Toggle | Command::Frames(_) | Command::Cut(_))
    )
}

// How far a handle of the cut goes with one key, in seconds.
pub fn edge_step(event: &KeyEvent, frame: f64) -> Option<f64> {
    let held = event.modifiers;
    if held.control || held.alt || held.meta {
        return None;
    }
    let step = if held.shift { 1.0 } else { frame };
    let is = |key: Key| crate::keys::is(event, key);
    if is(Key::LeftArrow) || is(Key::DownArrow) {
        Some(-step)
    } else if is(Key::RightArrow) || is(Key::UpArrow) {
        Some(step)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::view::menu::PLAYER_HELP;
    use slint::SharedString;

    use super::*;
    use crate::keys::help;

    fn pressed(text: impl Into<SharedString>) -> KeyEvent {
        let mut event = KeyEvent::default();
        event.text = text.into();
        event
    }

    #[test]
    fn every_key_of_the_help_does_what_it_says() {
        for (keys, label) in PLAYER_HELP {
            let expected = match label {
                "shortcuts.playPause" => vec![Command::Toggle],
                "shortcuts.seek" => vec![Command::Seconds(-1.0), Command::Seconds(1.0)],
                "shortcuts.frame" => vec![Command::Frames(-1.0), Command::Frames(1.0)],
                "shortcuts.cutPoints" => [CutEdge::Start, CutEdge::End].map(Command::Cut).into(),
                "shortcuts.jumpCut" => [CutEdge::Start, CutEdge::End].map(Command::GoTo).into(),
                "shortcuts.seekFurther" => vec![Command::Seconds(-5.0), Command::Seconds(5.0)],
                "shortcuts.mute" => vec![Command::Sound],
                "shortcuts.volume" => vec![Command::Louder(5.0), Command::Louder(-5.0)],
                "shortcuts.export" => vec![Command::Export],
                "shortcuts.copy" => vec![Command::Copy],
                "shortcuts.trash" => vec![Command::Trash],
                "shortcuts.beside" => vec![Command::Beside(-1), Command::Beside(1)],
                "shortcuts.fullscreen" => vec![Command::Fullscreen],
                "shortcuts.back" => vec![Command::Back],
                other => panic!("line of the help without its key: {other}"),
            };
            let done: Vec<_> = help::presses(keys).iter().filter_map(command).collect();
            assert_eq!(done, expected, "{label}");
        }
    }

    #[test]
    fn each_key_of_the_player_has_its_command() {
        for (key, expected) in [
            (SharedString::from(" "), Command::Toggle),
            (Key::LeftArrow.into(), Command::Seconds(-1.0)),
            (Key::RightArrow.into(), Command::Seconds(1.0)),
            (",".into(), Command::Frames(-1.0)),
            (".".into(), Command::Frames(1.0)),
            (Key::Home.into(), Command::GoTo(CutEdge::Start)),
            (Key::End.into(), Command::GoTo(CutEdge::End)),
            ("I".into(), Command::Cut(CutEdge::Start)),
            ("o".into(), Command::Cut(CutEdge::End)),
            (Key::Escape.into(), Command::Back),
        ] {
            assert_eq!(command(&pressed(key)), Some(expected));
        }
        assert_eq!(command(&pressed("x")), None);
        assert_eq!(command(&pressed("c")), None, "only with Ctrl");
        let mut for_good = pressed(Key::Delete);
        for_good.modifiers.shift = true;
        assert_eq!(
            command(&for_good),
            None,
            "it has another meaning in Windows"
        );
    }

    #[test]
    fn a_shortcut_of_windows_or_of_the_app_is_not_a_key_of_the_player() {
        let holds: [fn(&mut KeyEvent); 3] = [
            |event| event.modifiers.control = true,
            |event| event.modifiers.alt = true,
            |event| event.modifiers.meta = true,
        ];
        for hold in holds {
            let mut event = pressed("i");
            hold(&mut event);
            assert_eq!(command(&event), None);
            event.text = Key::LeftArrow.into();
            assert_eq!(edge_step(&event, 0.02), None);
        }
    }

    #[test]
    fn holding_a_key_moves_on_but_does_not_play_and_pause_in_turn() {
        let mut event = pressed(" ");
        event.repeat = true;
        assert_eq!(command(&event), None);
        for key in [Key::Delete, Key::PageDown] {
            event.text = key.into();
            assert_eq!(command(&event), None);
        }
        event.text = Key::RightArrow.into();
        assert_eq!(command(&event), Some(Command::Seconds(1.0)));
    }

    #[test]
    fn a_slider_keeps_the_keys_that_would_play_or_cut_the_clip() {
        for key in [" ", ",", ".", "i", "O"] {
            assert!(stays_on_a_slider(&pressed(key)), "{key}");
        }
        for key in [Key::Escape, Key::Delete, Key::Home] {
            assert!(!stays_on_a_slider(&pressed(key)));
        }
        assert!(!stays_on_a_slider(&pressed("f")));
    }

    #[test]
    fn a_handle_moves_by_one_image_or_by_one_second() {
        let mut event = pressed(Key::RightArrow);
        assert_eq!(edge_step(&event, 0.02), Some(0.02));
        event.modifiers.shift = true;
        assert_eq!(edge_step(&event, 0.02), Some(1.0));
        event.text = Key::LeftArrow.into();
        assert_eq!(edge_step(&event, 0.02), Some(-1.0));
        assert_eq!(edge_step(&pressed(" "), 0.02), None);
    }
}

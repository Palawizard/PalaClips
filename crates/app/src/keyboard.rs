use palaclips_app_core::hotkeys::Modifiers;
use palaclips_app_core::view::settings::hotkeys::KeyPress;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use slint::winit_030::winit::platform::scancode::PhysicalKeyExtScancode;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MAP_VIRTUAL_KEY_TYPE, MAPVK_VK_TO_CHAR, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, VIRTUAL_KEY,
    VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_8, VK_OEM_102,
    VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS,
};

// Slint does not tell the digits, the punctuation and the numeric pad of every keyboard apart.
#[derive(Debug, Default)]
pub struct Keyboard {
    held: ModifiersState,
    alt_graph: bool,
}

impl Keyboard {
    pub fn read(&mut self, event: &WindowEvent) -> Option<KeyPress> {
        match event {
            WindowEvent::ModifiersChanged(held) => {
                self.held = held.state();
                None
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let pressed = event.state.is_pressed();
                if event.logical_key == Key::Named(NamedKey::AltGraph) {
                    self.alt_graph = pressed;
                }
                (pressed && !is_synthetic).then(|| KeyPress {
                    held: self.modifiers(),
                    code: code_of(event.physical_key),
                    repeated: event.repeat,
                })
            }
            _ => None,
        }
    }

    // Windows takes AltGr for Ctrl+Alt in a shortcut, winit for none of the two.
    fn modifiers(&self) -> Modifiers {
        Modifiers {
            ctrl: self.held.control_key() || self.alt_graph,
            alt: self.held.alt_key() || self.alt_graph,
            shift: self.held.shift_key(),
            windows: self.held.super_key(),
        }
    }
}

// Windows knows the keys that type something by what is printed on them, not by their place.
fn code_of(physical: PhysicalKey) -> String {
    let scancode = physical.to_scancode().unwrap_or_default();
    let key = VIRTUAL_KEY(translated(scancode, MAPVK_VSC_TO_VK_EX) as u16);
    match (printed(key), physical) {
        (Some(code), _) => code,
        (None, PhysicalKey::Code(code)) => format!("{code:?}"),
        (None, PhysicalKey::Unidentified(_)) => String::new(),
    }
}

fn translated(code: u32, how: MAP_VIRTUAL_KEY_TYPE) -> u32 {
    // SAFETY: takes and returns numbers only.
    unsafe { MapVirtualKeyW(code, how) }
}

fn printed(key: VIRTUAL_KEY) -> Option<String> {
    let name = match key {
        VIRTUAL_KEY(code @ 0x30..=0x39) => return Some(format!("Digit{}", char::from(code as u8))),
        VIRTUAL_KEY(code @ 0x41..=0x5a) => return Some(format!("Key{}", char::from(code as u8))),
        VK_OEM_PLUS => "Equal",
        VK_OEM_COMMA => "Comma",
        VK_OEM_MINUS => "Minus",
        VK_OEM_PERIOD => "Period",
        VK_OEM_1 => "Semicolon",
        VK_OEM_2 => "Slash",
        VK_OEM_3 => "Backquote",
        VK_OEM_4 => "BracketLeft",
        VK_OEM_5 => "Backslash",
        VK_OEM_6 => "BracketRight",
        VK_OEM_7 => "Quote",
        // No shortcut can use them: what they type tells the user which key was refused.
        VK_OEM_8 | VK_OEM_102 => {
            let typed = translated(key.0.into(), MAPVK_VK_TO_CHAR);
            return char::from_u32(typed).map(String::from);
        }
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use palaclips_app_core::hotkeys::{self, Key as HotkeyKey};
    use slint::winit_030::winit::keyboard::KeyCode;
    use windows::Win32::UI::Input::KeyboardAndMouse::MAPVK_VK_TO_VSC_EX;

    use super::*;

    #[test]
    fn a_letter_is_the_one_printed_on_the_key_whatever_the_keyboard() {
        for letter in 'A'..='Z' {
            let scancode = translated(letter.into(), MAPVK_VK_TO_VSC_EX);
            let physical = PhysicalKey::from_scancode(scancode);
            assert_eq!(code_of(physical), format!("Key{letter}"), "{physical:?}");
        }
    }

    #[test]
    fn a_key_that_types_nothing_has_the_name_a_shortcut_knows() {
        for code in [
            KeyCode::F10,
            KeyCode::F13,
            KeyCode::Home,
            KeyCode::ArrowUp,
            KeyCode::Numpad5,
            KeyCode::NumpadDivide,
            KeyCode::NumpadEnter,
            KeyCode::NumpadDecimal,
        ] {
            let name = code_of(PhysicalKey::Code(code));
            assert_eq!(name, format!("{code:?}"));
            assert!(hotkeys::parse(&format!("Ctrl+{name}")).is_ok(), "{name}");
        }
    }

    #[test]
    fn every_key_of_a_shortcut_can_be_typed() {
        let everywhere = (0..=0xff).chain(0xe000..=0xe0ff).chain([0xe11d]);
        let physical = everywhere.map(PhysicalKey::from_scancode);
        let printed_keys = (0..=0xff).filter_map(|key| printed(VIRTUAL_KEY(key)));
        let typed: HashSet<String> = physical.map(code_of).chain(printed_keys).collect();
        let missing: Vec<_> = HotkeyKey::all()
            .map(|(key, _)| key.code())
            .filter(|code| !typed.contains(*code))
            .collect();
        assert_eq!(missing, ["MediaPlay", "MediaPause"]);
    }

    #[test]
    fn alt_gr_counts_as_ctrl_and_alt() {
        let keyboard = Keyboard {
            held: ModifiersState::SHIFT,
            alt_graph: true,
        };
        let expected = Modifiers {
            ctrl: true,
            alt: true,
            shift: true,
            windows: false,
        };
        assert_eq!(keyboard.modifiers(), expected);
    }
}

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::mpsc::channel;
use std::time::Duration;

use global_hotkey::hotkey::{Code, HotKey, Modifiers as HotKeyModifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use palaclips_app_core::hotkeys::{Modifiers, Shortcut};

use crate::app;

const PATIENCE: Duration = Duration::from_secs(2);
const NOT_ANSWERED: &str = "pas de réponse du fil de la fenêtre";

thread_local! {
    static MANAGER: OnceCell<GlobalHotKeyManager> = const { OnceCell::new() };
    static REGISTERED: RefCell<HashMap<u32, Shortcut>> = RefCell::default();
}

pub fn start(pressed: impl Fn(u32) + Send + Sync + 'static) -> Result<(), global_hotkey::Error> {
    let manager = GlobalHotKeyManager::new()?;
    MANAGER.with(|slot| slot.set(manager)).ok();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state() == HotKeyState::Pressed {
            pressed(event.id());
        }
    }));
    Ok(())
}

pub fn registered(id: u32) -> Option<Shortcut> {
    REGISTERED.with_borrow(|registered| registered.get(&id).copied())
}

pub fn register(shortcut: &Shortcut) -> Result<(), String> {
    let shortcut = *shortcut;
    if is_theirs() {
        return register_here(&shortcut);
    }
    in_the_window(move || register_here(&shortcut)).unwrap_or_else(|| Err(NOT_ANSWERED.into()))
}

pub fn unregister(shortcut: &Shortcut) {
    let shortcut = *shortcut;
    if is_theirs() {
        unregister_here(&shortcut);
    } else if in_the_window(move || unregister_here(&shortcut)).is_none() {
        tracing::warn!(
            key = shortcut.key.code(),
            "raccourci non libéré : {NOT_ANSWERED}"
        );
    }
}

// Windows ties a shortcut to the thread that asked for it: https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-registerhotkey#remarks
fn is_theirs() -> bool {
    MANAGER.with(|slot| slot.get().is_some())
}

fn in_the_window<T: Send + 'static>(action: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (answer, answered) = channel();
    app::on_main_thread(move || {
        answer.send(action()).ok();
    });
    answered.recv_timeout(PATIENCE).ok()
}

fn register_here(shortcut: &Shortcut) -> Result<(), String> {
    let hotkey =
        to_hotkey(shortcut).ok_or_else(|| format!("touche inconnue {}", shortcut.key.code()))?;
    with_manager(|manager| manager.register(hotkey))?;
    REGISTERED.with_borrow_mut(|registered| registered.insert(hotkey.id(), *shortcut));
    Ok(())
}

fn unregister_here(shortcut: &Shortcut) {
    let Some(hotkey) = to_hotkey(shortcut) else {
        return;
    };
    REGISTERED.with_borrow_mut(|registered| registered.remove(&hotkey.id()));
    if let Err(error) = with_manager(|manager| manager.unregister(hotkey)) {
        tracing::warn!(%error, %hotkey, "raccourci non libéré");
    }
}

fn with_manager(
    action: impl FnOnce(&GlobalHotKeyManager) -> Result<(), global_hotkey::Error>,
) -> Result<(), String> {
    MANAGER.with(|slot| {
        let manager = slot
            .get()
            .ok_or("raccourcis demandés hors du fil de la fenêtre")?;
        action(manager).map_err(|error| error.to_string())
    })
}

fn to_hotkey(shortcut: &Shortcut) -> Option<HotKey> {
    let Modifiers {
        ctrl,
        alt,
        shift,
        windows,
    } = shortcut.modifiers;
    let mut modifiers = HotKeyModifiers::empty();
    modifiers.set(HotKeyModifiers::CONTROL, ctrl);
    modifiers.set(HotKeyModifiers::ALT, alt);
    modifiers.set(HotKeyModifiers::SHIFT, shift);
    modifiers.set(HotKeyModifiers::META, windows);
    let key = Code::from_str(shortcut.key.code()).ok()?;
    Some(HotKey::new(Some(modifiers), key))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use palaclips_app_core::hotkeys::Key;

    use super::*;
    use crate::testing::main_thread;

    #[test]
    fn every_key_is_known_to_windows_under_its_own_number() {
        let mut ids = HashSet::new();
        for (key, _) in Key::all() {
            for text in [
                format!("Ctrl+Alt+{}", key.code()),
                format!("Shift+Super+{}", key.code()),
            ] {
                let shortcut = Shortcut::from_str(&text).expect("shortcut");
                assert!(
                    ids.insert(to_hotkey(&shortcut).expect("known key").id()),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn each_modifier_is_the_one_asked_for() {
        for (text, modifier) in [
            ("Ctrl+F10", HotKeyModifiers::CONTROL),
            ("Alt+F10", HotKeyModifiers::ALT),
            ("Shift+F10", HotKeyModifiers::SHIFT),
            ("Super+F10", HotKeyModifiers::META),
        ] {
            let shortcut = Shortcut::from_str(text).expect("shortcut");
            let expected = HotKey::new(Some(modifier), Code::F10);
            assert_eq!(to_hotkey(&shortcut), Some(expected), "{text}");
        }
    }

    // The versions built with Tauri read the shortcuts of the settings with this library.
    fn assert_read_alike(text: &str) {
        let ours = Shortcut::from_str(text).ok();
        let theirs = HotKey::from_str(text).ok();
        assert_eq!(ours.as_ref().and_then(to_hotkey), theirs, "{text}");
    }

    #[test]
    fn every_key_name_is_read_like_the_library_does() {
        for (key, others) in Key::all() {
            let code = key.code();
            assert!(Shortcut::from_str(code).is_ok(), "{code}");
            let short = code.trim_start_matches("Key").trim_start_matches("Digit");
            for name in [code, short].iter().chain(others) {
                assert_read_alike(name);
                assert_read_alike(&format!("Ctrl+Alt+{}", name.to_lowercase()));
            }
        }
    }

    #[test]
    fn modifiers_are_read_like_the_library_does() {
        for name in [
            "Control",
            "ctrl",
            "CmdOrCtrl",
            "CommandOrControl",
            "CommandOrCtrl",
            "CmdOrControl",
            "Option",
            "ALT",
            "shift",
            "Command",
            "cmd",
            "Super",
        ] {
            assert_read_alike(&format!("{name}+F10"));
            assert_read_alike(&format!(" {name} + Shift + s "));
        }
    }

    #[test]
    fn malformed_shortcuts_are_refused() {
        for text in [
            "",
            "+",
            "Alt",
            "Alt+",
            "+F10",
            "Ctrl++",
            "Ctrl+A+B",
            "Ctrl+C+Shift",
            "Ctrl+Alt",
            "Banane+F10",
            "Meta+F10",
            "Win+F10",
            "F25",
            "Ctrl+Key",
            "Ctrl+Digit",
            "Ctrl+é",
        ] {
            assert!(Shortcut::from_str(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_shortcut_asked_from_another_thread_is_given_to_the_one_of_the_window() {
        main_thread::open();
        let home = main_thread::home();
        let asked = std::thread::spawn(move || {
            main_thread::join(home);
            in_the_window(|| std::thread::current().id())
        });
        while !asked.is_finished() {
            main_thread::run();
            std::thread::yield_now();
        }
        let ran = asked.join().expect("thread");
        assert_eq!(ran, Some(std::thread::current().id()));
    }

    #[test]
    fn a_shortcut_is_refused_without_a_window_to_ask() {
        let shortcut = Shortcut::from_str("Alt+F10").expect("shortcut");
        assert_eq!(register(&shortcut), Err(NOT_ANSWERED.to_owned()));
    }
}

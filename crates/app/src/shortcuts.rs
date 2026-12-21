use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::str::FromStr;

use global_hotkey::hotkey::{Code, HotKey, Modifiers as HotKeyModifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use palaclips_app_core::hotkeys::{Modifiers, Shortcut};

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
    let hotkey =
        to_hotkey(shortcut).ok_or_else(|| format!("touche inconnue {}", shortcut.key.code()))?;
    with_manager(|manager| manager.register(hotkey))?;
    REGISTERED.with_borrow_mut(|registered| registered.insert(hotkey.id(), *shortcut));
    Ok(())
}

pub fn unregister(shortcut: &Shortcut) {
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

    #[test]
    fn a_shortcut_asked_from_another_thread_is_refused() {
        let shortcut = Shortcut::from_str("Alt+F10").expect("shortcut");
        assert!(register(&shortcut).is_err());
    }
}

use palaclips_engine::events::{Localized, Severity};

use super::AppCore;
use crate::actions;
use crate::hotkeys::{self, HotkeyAction, Hotkeys, Shortcut};
use crate::i18n;
use crate::status::{HOTKEY_UNAVAILABLE, HOTKEYS_TAKEN, alert, hotkey_unavailable};

const HOTKEYS_INVALID: &str = "hotkeys_invalid";

impl AppCore {
    fn usable_hotkeys(&self) -> Vec<(HotkeyAction, Shortcut)> {
        hotkeys::validate(&self.hotkeys())
            .or_else(|_| hotkeys::validate(&Hotkeys::default()))
            .unwrap_or_default()
    }

    pub fn hotkeys_in_use(&self) -> Hotkeys {
        Hotkeys::from_bindings(&self.usable_hotkeys())
    }

    pub(super) fn start_hotkeys(&self) {
        if let Err(reason) = hotkeys::validate(&self.hotkeys()) {
            tracing::warn!(%reason, "saved hotkeys are not valid, the default ones replace them");
            self.publish(alert(
                Severity::Warning,
                Localized::new(HOTKEYS_INVALID).with("reason", reason),
            ));
        }
        self.say_unavailable(&self.register_hotkeys(&self.usable_hotkeys()));
        // Nobody looks at the app when it starts with Windows.
        let alerts = self.status().unwrap_or_default().alerts;
        let codes = [HOTKEYS_INVALID, HOTKEY_UNAVAILABLE];
        for alert in alerts
            .iter()
            .filter(|alert| codes.contains(&alert.text.code))
        {
            let body = i18n::render(self.language(), &alert.text);
            self.tell_quietly("toast.hotkeyUnavailable", body);
        }
    }

    // An alert that still holds is left as it is: raised again, it would come back once closed.
    fn say_unavailable(&self, failed: &[(HotkeyAction, Shortcut)]) {
        let taken: Vec<String> = failed
            .iter()
            .map(|(_, keys)| hotkeys::canonical(keys))
            .collect();
        let taken = (!taken.is_empty()).then(|| taken.join(", "));
        let mut alerts = self.status().unwrap_or_default().alerts.into_iter();
        let said = alerts.find(|alert| alert.text.code == HOTKEY_UNAVAILABLE);
        let said = said.map(|alert| alert.text.params["keys"].clone());
        if said == taken.clone().map(Into::into) {
            return;
        }
        self.clear_alert(HOTKEY_UNAVAILABLE);
        if let Some(keys) = taken {
            self.publish(hotkey_unavailable(&keys));
        }
    }

    pub fn unavailable_hotkeys(&self) -> Vec<HotkeyAction> {
        self.unavailable
            .lock()
            .map(|unavailable| unavailable.clone())
            .unwrap_or_default()
    }

    pub fn hotkeys_kept_from_games(&self) -> Vec<HotkeyAction> {
        self.hotkeys_in_use()
            .bindings()
            .into_iter()
            .filter(|(_, keys)| {
                hotkeys::parse(keys).is_ok_and(|shortcut| hotkeys::kept_from_games(&shortcut))
            })
            .map(|(action, _)| action)
            .collect()
    }

    fn action_of(&self, shortcut: &Shortcut) -> Option<HotkeyAction> {
        self.shortcuts.lock().ok().and_then(|shortcuts| {
            shortcuts
                .iter()
                .find(|(_, registered)| registered == shortcut)
                .map(|(action, _)| *action)
        })
    }

    pub fn run_hotkey(&self, shortcut: &Shortcut) {
        let Some(action) = self.action_of(shortcut) else {
            return;
        };
        self.run_from_outside(actions::of_hotkey(action, self.state()), action.text());
    }

    pub(super) fn register_hotkeys(
        &self,
        bindings: &[(HotkeyAction, Shortcut)],
    ) -> Vec<(HotkeyAction, Shortcut)> {
        let mut failed = Vec::new();
        let mut registered = Vec::new();
        for (action, shortcut) in bindings {
            match self.shell.register_hotkey(shortcut) {
                Ok(()) => registered.push((*action, *shortcut)),
                Err(error) => {
                    tracing::warn!(%error, keys = %hotkeys::canonical(shortcut), "hotkey not available");
                    failed.push((*action, *shortcut));
                }
            }
        }
        if let Ok(mut shortcuts) = self.shortcuts.lock() {
            *shortcuts = registered;
        }
        if let Ok(mut unavailable) = self.unavailable.lock() {
            *unavailable = failed.iter().map(|(action, _)| *action).collect();
        }
        self.refresh_tray();
        failed
    }

    pub fn suspend_hotkeys(&self) {
        let shortcuts = self
            .shortcuts
            .lock()
            .map(|mut shortcuts| std::mem::take(&mut *shortcuts))
            .unwrap_or_default();
        for (_, shortcut) in shortcuts {
            self.shell.unregister_hotkey(&shortcut);
        }
    }

    pub fn resume_hotkeys(&self) {
        self.suspend_hotkeys();
        self.say_unavailable(&self.register_hotkeys(&self.usable_hotkeys()));
    }

    pub fn set_hotkeys(&self, wanted: &Hotkeys) -> Result<(), Localized> {
        self.replace_hotkeys(wanted, |_| true)
    }

    // Another shortcut that is taken does not keep this one from being changed.
    pub fn set_hotkey(&self, action: HotkeyAction, keys: Option<String>) -> Result<(), Localized> {
        let wanted = self.hotkeys_in_use().with(action, keys);
        self.replace_hotkeys(&wanted, |changed| changed == action)
    }

    fn replace_hotkeys(
        &self,
        wanted: &Hotkeys,
        asked: impl Fn(HotkeyAction) -> bool,
    ) -> Result<(), Localized> {
        // They may be suspended while the user types the new ones.
        let bindings = hotkeys::validate(wanted).inspect_err(|_| self.resume_hotkeys())?;
        let previous = self.usable_hotkeys();
        self.suspend_hotkeys();
        let failed = self.register_hotkeys(&bindings).into_iter();
        let (refused, others): (Vec<_>, Vec<_>) = failed.partition(|(action, _)| asked(*action));
        if !refused.is_empty() {
            self.suspend_hotkeys();
            self.register_hotkeys(&previous);
            let taken: Vec<String> = refused
                .iter()
                .map(|(_, shortcut)| hotkeys::canonical(shortcut))
                .collect();
            return Err(Localized::new(HOTKEYS_TAKEN).with("keys", taken.join(", ")));
        }
        let saved = Hotkeys::from_bindings(&bindings);
        self.update(|settings| settings.hotkeys = saved)
            .inspect_err(|_| {
                self.suspend_hotkeys();
                self.register_hotkeys(&previous);
            })?;
        self.clear_alert(HOTKEYS_INVALID);
        self.say_unavailable(&others);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::EngineEvent;

    use super::*;
    use crate::AppEvent;
    use crate::app::AppPaths;
    use crate::testing::{FakeShell, Scratch, TestApp};

    fn hotkeys(save_replay: &str) -> Hotkeys {
        Hotkeys {
            save_replay: Some(save_replay.to_owned()),
            toggle_replay: None,
            toggle_recording: None,
        }
    }

    #[test]
    fn new_shortcuts_replace_the_old_ones_and_are_saved_in_one_form() {
        let app = TestApp::new("new-hotkeys");
        app.core.resume_hotkeys();
        app.core
            .set_hotkeys(&hotkeys("shift+control+KeyS"))
            .expect("set");
        assert_eq!(app.shell.registered(), ["Ctrl+Shift+S"]);
        assert_eq!(app.core.hotkeys(), hotkeys("Ctrl+Shift+S"));
        assert!(matches!(
            app.shell.events().last(),
            Some(AppEvent::HotkeysChanged)
        ));
    }

    #[test]
    fn saved_shortcuts_that_became_invalid_are_announced_until_new_ones_are_chosen() {
        let app = TestApp::new("hotkeys-became-invalid");
        app.core
            .update(|settings| settings.hotkeys = hotkeys("G"))
            .expect("settings");
        app.core.start_hotkeys();
        assert_eq!(app.shell.registered().len(), 3);
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts[0].text.code, "hotkeys_invalid");
        assert_eq!(
            alerts[0].text.params["reason"]["code"],
            "hotkey_needs_modifier"
        );
        assert_eq!(app.core.hotkeys_in_use(), Hotkeys::default());
        let [(title, body)] = &app.shell.toasts()[..] else {
            panic!("{:?}", app.shell.toasts());
        };
        assert_eq!(title, "Raccourci indisponible");
        assert!(body.contains("par défaut"), "{body}");
        app.core.set_hotkeys(&hotkeys("F8")).expect("set");
        assert_eq!(app.core.hotkeys_in_use(), hotkeys("F8"));
        assert!(app.core.status().expect("status").alerts.is_empty());
        assert_eq!(
            app.core.hotkeys_kept_from_games(),
            [HotkeyAction::SaveReplay]
        );
    }

    #[test]
    fn a_shortcut_taken_by_another_app_leaves_the_previous_ones_in_place() {
        let app = TestApp::new("taken-hotkey");
        app.core.resume_hotkeys();
        let before = app.shell.registered();
        app.shell.take_shortcut("Ctrl+Shift+S");
        let refused = app
            .core
            .set_hotkeys(&hotkeys("Ctrl+Shift+S"))
            .expect_err("taken");
        assert_eq!(refused.code, "hotkeys_taken");
        assert_eq!(refused.params["keys"], "Ctrl+Shift+S");
        assert_eq!(app.shell.registered(), before);
        assert_eq!(app.core.hotkeys(), Hotkeys::default());
        assert!(app.core.unavailable_hotkeys().is_empty());
    }

    #[test]
    fn a_shortcut_is_changed_while_another_one_stays_taken() {
        let app = TestApp::new("one-of-the-hotkeys");
        app.shell.take_shortcut("Ctrl+Alt+F9");
        app.shell.take_shortcut("Alt+F10");
        app.core.resume_hotkeys();
        let change = |keys: &str| {
            app.core
                .set_hotkey(HotkeyAction::SaveReplay, Some(keys.into()))
        };
        let refused = change("Alt+F10").expect_err("taken");
        assert_eq!(refused.code, HOTKEYS_TAKEN);
        assert_eq!(refused.params["keys"], "Alt+F10", "the one asked for");
        change("F8").expect("free");
        assert_eq!(app.shell.registered(), ["F8", "Ctrl+Alt+F10"]);
        let other = Hotkeys::default().toggle_recording;
        assert_eq!(app.core.hotkeys().toggle_recording, other, "kept");
        assert_eq!(
            app.core.unavailable_hotkeys(),
            [HotkeyAction::ToggleRecording]
        );
    }

    #[test]
    fn shortcuts_that_cannot_be_saved_give_way_to_the_previous_ones() {
        let dir = Scratch::new("unsaved-hotkeys");
        std::fs::write(dir.join("settings.json"), r#"{ "schema_version": 99 }"#).expect("write");
        let shell = FakeShell::default();
        let (core, _) = AppCore::load(Box::new(shell.clone()), AppPaths::Inside(dir.to_path_buf()));
        core.resume_hotkeys();
        let before = shell.registered();
        let refused = core
            .set_hotkeys(&hotkeys("Ctrl+Shift+S"))
            .expect_err("read only");
        assert_eq!(refused.code, "settings_read_only");
        assert_eq!(shell.registered(), before);
        assert_eq!(core.hotkeys(), Hotkeys::default());
    }

    #[test]
    fn a_refused_shortcut_changes_nothing() {
        let app = TestApp::new("refused-hotkey");
        app.core.resume_hotkeys();
        let before = app.shell.registered();
        assert!(app.core.set_hotkeys(&hotkeys("Alt+F4")).is_err());
        assert_eq!(app.shell.registered(), before);
    }

    #[test]
    fn a_refused_shortcut_gives_back_the_ones_suspended_to_type_it() {
        let app = TestApp::new("refused-while-suspended");
        app.core.resume_hotkeys();
        let before = app.shell.registered();
        app.shell.take_shortcut("Ctrl+Shift+S");
        for refused in ["Alt+F4", "Ctrl+Shift+S"] {
            app.core.suspend_hotkeys();
            assert!(app.core.set_hotkeys(&hotkeys(refused)).is_err());
            assert_eq!(app.shell.registered(), before, "{refused}");
        }
    }

    #[test]
    fn each_shortcut_leads_to_its_own_action_until_it_is_suspended() {
        let app = TestApp::new("hotkey-actions");
        app.core.resume_hotkeys();
        let bindings = hotkeys::validate(&Hotkeys::default()).expect("defaults");
        assert_eq!(bindings.len(), 3);
        for (action, shortcut) in &bindings {
            assert_eq!(app.core.action_of(shortcut), Some(*action));
        }
        let other = hotkeys::validate(&hotkeys("Ctrl+Shift+S")).expect("other");
        assert_eq!(app.core.action_of(&other[0].1), None);
        app.core.suspend_hotkeys();
        assert_eq!(app.core.action_of(&bindings[0].1), None);
    }

    #[test]
    fn the_save_shortcut_reaches_the_engine() {
        let app = TestApp::with_engine("save-shortcut");
        app.core.start_hotkeys();
        let save = hotkeys::validate(&Hotkeys::default()).expect("defaults")[0];
        assert_eq!(save.0, HotkeyAction::SaveReplay);
        app.core.run_hotkey(&save.1);
        app.shell.wait_for(|event| {
            matches!(event, AppEvent::Engine(EngineEvent::Alert { text, .. }) if text.code == "clip_save_failed")
        });
    }

    #[test]
    fn saved_shortcuts_that_make_no_sense_never_leave_the_app_without_any() {
        let app = TestApp::new("invalid-hotkeys");
        app.core
            .update(|settings| settings.hotkeys = hotkeys("Banane+F10"))
            .expect("settings");
        let defaults = ["Alt+F10", "Ctrl+Alt+F10", "Ctrl+Alt+F9"];
        app.core.start_hotkeys();
        assert_eq!(app.shell.registered(), defaults);
        app.core.resume_hotkeys();
        assert_eq!(app.shell.registered(), defaults);
    }

    #[test]
    fn a_shortcut_taken_at_launch_is_reported() {
        let app = TestApp::new("taken-at-launch");
        app.shell.take_shortcut("Alt+F10");
        app.core.start_hotkeys();
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].text.code, "hotkey_unavailable");
        let [(title, body)] = &app.shell.toasts()[..] else {
            panic!("{:?}", app.shell.toasts());
        };
        assert_eq!(title, "Raccourci indisponible");
        assert!(body.contains("Alt+F10"), "{body}");
        assert!(app.shell.sounds().is_empty());
        app.core.resume_hotkeys();
        assert_eq!(app.shell.toasts().len(), 1, "told at launch only");
    }

    #[test]
    fn a_shortcut_that_was_taken_is_no_longer_reported_once_replaced() {
        let app = TestApp::new("taken-then-replaced");
        app.shell.take_shortcut("Alt+F10");
        app.shell.take_shortcut("Ctrl+Alt+F9");
        app.core.start_hotkeys();
        let reported = || -> Vec<serde_json::Value> {
            let alerts = app.core.status().expect("status").alerts.into_iter();
            alerts
                .map(|alert| alert.text.params["keys"].clone())
                .collect()
        };
        assert_eq!(reported(), ["Alt+F10, Ctrl+Alt+F9"], "all in one alert");
        let replace = |action, keys: &str| app.core.set_hotkey(action, Some(keys.into()));
        replace(HotkeyAction::SaveReplay, "F8").expect("free");
        assert_eq!(reported(), ["Ctrl+Alt+F9"], "still taken");
        replace(HotkeyAction::ToggleRecording, "F7").expect("free");
        assert!(reported().is_empty());
    }

    #[test]
    fn a_taken_shortcut_is_reported_once_and_no_longer_once_the_other_app_lets_it_go() {
        let app = TestApp::new("taken-then-given-back");
        app.shell.take_shortcut("Ctrl+Alt+F9");
        app.core.start_hotkeys();
        let raised = || -> Vec<u64> {
            let alerts = app.core.status().expect("status").alerts;
            alerts.iter().map(|alert| alert.raised).collect()
        };
        let first = raised();
        assert_eq!(first.len(), 1);
        let replaced = app
            .core
            .set_hotkey(HotkeyAction::SaveReplay, Some("F8".into()));
        replaced.expect("free");
        app.core.resume_hotkeys();
        assert_eq!(raised(), first, "closed, it stays closed");
        app.shell.give_back_shortcuts();
        app.core.resume_hotkeys();
        assert!(raised().is_empty());
        app.shell.take_shortcut("F8");
        app.core.resume_hotkeys();
        assert_eq!(raised().len(), 1);
    }

    #[test]
    fn suspended_shortcuts_come_back_and_missing_ones_are_reported() {
        let app = TestApp::new("suspended-hotkeys");
        app.core.resume_hotkeys();
        app.core.suspend_hotkeys();
        assert!(app.shell.registered().is_empty());
        app.shell.take_shortcut("Alt+F10");
        app.core.resume_hotkeys();
        assert_eq!(app.shell.registered(), ["Ctrl+Alt+F10", "Ctrl+Alt+F9"]);
        assert_eq!(app.core.unavailable_hotkeys(), [HotkeyAction::SaveReplay]);
    }
}

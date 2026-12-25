use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_DWORD, RegCloseKey,
    RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::{PCWSTR, w};

use crate::error::Result;

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

// What Windows shows without a value: a dark taskbar, light applications.
const TASKBAR: (PCWSTR, bool) = (w!("SystemUsesLightTheme"), false);
const APPS: (PCWSTR, bool) = (w!("AppsUseLightTheme"), true);

pub fn is_light() -> bool {
    is_light_in(HKEY_CURRENT_USER, TASKBAR)
}

pub fn apps_are_light() -> bool {
    is_light_in(HKEY_CURRENT_USER, APPS)
}

fn is_light_in(user: HKEY, (name, without_a_value): (PCWSTR, bool)) -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` holds the four bytes announced in `size`, and only a DWORD is accepted.
    let read = unsafe {
        RegGetValueW(
            user,
            PERSONALIZE,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    if read.is_ok() {
        value == 1
    } else {
        without_a_value
    }
}

fn themes_in(user: HKEY) -> [bool; 2] {
    [TASKBAR, APPS].map(|theme| is_light_in(user, theme))
}

struct ThemeKey(HKEY);

impl Drop for ThemeKey {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `follow` and is closed once.
        unsafe { RegCloseKey(self.0) }.ok().ok();
    }
}

struct Changed(HANDLE);

impl Drop for Changed {
    fn drop(&mut self) {
        // SAFETY: the event was created by `follow` and is closed once.
        unsafe { CloseHandle(self.0) }.ok();
    }
}

pub fn on_theme_change(changed: impl Fn() + Send + 'static) -> Result<()> {
    std::thread::Builder::new()
        .name("palaclips-theme".into())
        .spawn(move || {
            if let Err(error) = follow(HKEY_CURRENT_USER, &changed) {
                tracing::warn!(%error, "Windows theme not followed");
            }
        })?;
    Ok(())
}

fn follow(user: HKEY, changed: &impl Fn()) -> windows::core::Result<()> {
    let mut key = HKEY::default();
    // SAFETY: `key` receives the opened key, closed by `ThemeKey`.
    unsafe { RegOpenKeyExW(user, PERSONALIZE, None, KEY_NOTIFY, &mut key) }.ok()?;
    let key = ThemeKey(key);
    // SAFETY: creates an unnamed auto-reset event, closed by `Changed`.
    let event = Changed(unsafe { CreateEventW(None, false, false, None) }?);
    let mut shown = themes_in(user);
    loop {
        // SAFETY: the key and the event stay open until this function returns.
        unsafe {
            RegNotifyChangeKeyValue(
                key.0,
                false,
                REG_NOTIFY_CHANGE_LAST_SET,
                Some(event.0),
                true,
            )
        }
        .ok()?;
        // Read after asking for the notification: a change in between is not missed.
        let themes = themes_in(user);
        if themes != shown {
            shown = themes;
            changed();
        }
        // SAFETY: the event is open.
        unsafe { WaitForSingleObject(event.0, INFINITE) };
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use windows::Win32::System::Registry::{
        KEY_ALL_ACCESS, REG_DWORD, REG_PROCESS_APPKEY, RegDeleteTreeW, RegLoadAppKeyW,
        RegSetKeyValueW,
    };
    use windows::core::HSTRING;

    use super::*;

    const SOON: Duration = Duration::from_millis(200);
    const PATIENCE: Duration = Duration::from_secs(10);

    fn private_hive(file: &Path) -> ThemeKey {
        let mut key = HKEY::default();
        let file = HSTRING::from(file);
        // SAFETY: `key` receives the root of a private hive kept in `file`, closed by `ThemeKey`.
        unsafe { RegLoadAppKeyW(&file, &mut key, KEY_ALL_ACCESS.0, REG_PROCESS_APPKEY, None) }
            .ok()
            .expect("hive");
        ThemeKey(key)
    }

    fn set(user: HKEY, name: PCWSTR, value: u32) {
        let size = size_of::<u32>() as u32;
        // SAFETY: `value` holds the four bytes announced.
        unsafe {
            RegSetKeyValueW(
                user,
                PERSONALIZE,
                name,
                REG_DWORD.0,
                Some((&raw const value).cast()),
                size,
            )
        }
        .ok()
        .expect("set");
    }

    #[test]
    fn only_a_change_of_theme_is_announced() {
        let dir = std::env::temp_dir().join(format!("palaclips-theme-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let hive = private_hive(&dir.join("user"));
        assert_eq!(themes_in(hive.0), [false, true], "without a value");
        set(hive.0, TASKBAR.0, 0);

        let (changed, changes) = channel();
        let user = hive.0.0 as usize;
        let following = std::thread::spawn(move || {
            follow(HKEY(user as *mut _), &|| changed.send(()).expect("send"))
        });
        // Only a change made once the thread listens is announced: the first ones may be too early.
        let mut light = 0;
        while changes.recv_timeout(SOON).is_err() {
            assert!(!following.is_finished(), "nobody follows the theme");
            light = 1 - light;
            set(hive.0, TASKBAR.0, light);
        }
        while changes.recv_timeout(SOON).is_ok() {}

        set(hive.0, w!("ColorPrevalence"), 1);
        assert!(changes.recv_timeout(SOON).is_err(), "another value");
        for (theme, value) in [(TASKBAR, 1 - light), (APPS, 0), (APPS, 1)] {
            set(hive.0, theme.0, value);
            assert!(changes.recv_timeout(PATIENCE).is_ok(), "the theme");
            assert_eq!(is_light_in(hive.0, theme), value == 1);
        }

        // SAFETY: the hive is open; without its key, the thread stops.
        unsafe { RegDeleteTreeW(hive.0, PERSONALIZE) }
            .ok()
            .expect("delete");
        assert!(following.join().expect("thread").is_err());
        drop(hive);
        std::fs::remove_dir_all(&dir).ok();
    }
}

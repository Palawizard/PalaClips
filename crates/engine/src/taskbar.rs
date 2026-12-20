use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_DWORD, RegCloseKey,
    RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::{PCWSTR, w};

use crate::error::Result;

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

pub fn is_light() -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` holds the four bytes announced in `size`, and only a DWORD is accepted.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE,
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && value == 1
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
            if let Err(error) = follow(&changed) {
                tracing::warn!(%error, "thème de la barre des tâches non suivi");
            }
        })?;
    Ok(())
}

fn follow(changed: &impl Fn()) -> windows::core::Result<()> {
    let mut key = HKEY::default();
    // SAFETY: `key` receives the opened key, closed by `ThemeKey`.
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PERSONALIZE, None, KEY_NOTIFY, &mut key) }.ok()?;
    let key = ThemeKey(key);
    // SAFETY: creates an unnamed auto-reset event, closed by `Changed`.
    let event = Changed(unsafe { CreateEventW(None, false, false, None) }?);
    let mut shown = is_light();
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
        let light = is_light();
        if light != shown {
            shown = light;
            changed();
        }
        // SAFETY: the event is open.
        unsafe { WaitForSingleObject(event.0, INFINITE) };
    }
}

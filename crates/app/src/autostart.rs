use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_BINARY, REG_SZ, REG_VALUE_TYPE, RRF_RT_ANY,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

pub const ARGUMENT: &str = "--autostart";

const VALUE: PCWSTR = w!("PalaClips");
const RUN: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run");
const APPROVED: PCWSTR =
    w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const APPROVAL: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[derive(Clone, Copy)]
struct Registry {
    machine: HKEY,
    user: HKEY,
}

const WINDOWS: Registry = Registry {
    machine: HKEY_LOCAL_MACHINE,
    user: HKEY_CURRENT_USER,
};

pub fn enabled() -> Result<bool> {
    WINDOWS.enabled()
}

pub fn set(enabled: bool) -> Result<()> {
    if enabled {
        WINDOWS.enable(&std::env::current_exe()?)
    } else {
        WINDOWS.disable()
    }
}

impl Registry {
    fn enabled(self) -> Result<bool> {
        for root in [self.machine, self.user] {
            if read(root, RUN)?.is_some() && approved(read(root, APPROVED)?.as_deref()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn enable(self, exe: &Path) -> Result<()> {
        let command = HSTRING::from(format!("\"{}\" {ARGUMENT}", exe.display()));
        let mut bytes: Vec<u8> = command.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        bytes.extend([0, 0]);
        write(self.user, RUN, REG_SZ, &bytes)?;
        write(self.user, APPROVED, REG_BINARY, &APPROVAL)
    }

    // The versions built with Tauri wrote for the whole machine when started as administrator.
    fn disable(self) -> Result<()> {
        delete(self.user, RUN)?;
        if read(self.machine, RUN)?.is_some() {
            delete(self.machine, RUN)?;
        }
        Ok(())
    }
}

fn approved(value: Option<&[u8]>) -> bool {
    value
        .and_then(<[u8]>::last_chunk::<8>)
        .is_none_or(|disabled_at| *disabled_at == [0; 8])
}

fn read(root: HKEY, key: PCWSTR) -> Result<Option<Vec<u8>>> {
    let mut bytes = vec![0u8; 64];
    loop {
        let mut size = bytes.len() as u32;
        // SAFETY: `bytes` holds the `size` bytes announced, and the names are static.
        let read = unsafe {
            RegGetValueW(
                root,
                key,
                VALUE,
                RRF_RT_ANY,
                None,
                Some(bytes.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        match read {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA => bytes.resize((size as usize).max(bytes.len() * 2), 0),
            result => {
                checked(result)?;
                bytes.truncate(size as usize);
                return Ok(Some(bytes));
            }
        }
    }
}

fn write(root: HKEY, key: PCWSTR, kind: REG_VALUE_TYPE, bytes: &[u8]) -> Result<()> {
    // SAFETY: `bytes` stays alive during the call and its exact length is given.
    checked(unsafe {
        RegSetKeyValueW(
            root,
            key,
            VALUE,
            kind.0,
            Some(bytes.as_ptr().cast()),
            bytes.len() as u32,
        )
    })
}

fn delete(root: HKEY, key: PCWSTR) -> Result<()> {
    // SAFETY: both names are static strings.
    match unsafe { RegDeleteKeyValueW(root, key, VALUE) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => checked(result),
    }
}

fn checked(result: WIN32_ERROR) -> Result<()> {
    if result.is_ok() {
        Ok(())
    } else {
        Err(Error::from(result))
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::Scratch;
    use windows::Win32::System::Registry::{
        KEY_ALL_ACCESS, REG_PROCESS_APPKEY, RegCloseKey, RegLoadAppKeyW,
    };

    use super::*;

    const EXE: &str = r"C:\Program Files\PalaClips\palaclips.exe";
    const REFUSAL: [u8; 12] = [3, 0, 0, 0, 9, 8, 7, 6, 5, 4, 3, 2];

    struct Hive(HKEY);

    impl Hive {
        fn new(dir: &Path, name: &str) -> Self {
            let mut key = HKEY::default();
            let file = HSTRING::from(dir.join(name).as_path());
            // SAFETY: `key` receives the root of a private hive kept in `file`.
            let loaded = unsafe {
                RegLoadAppKeyW(&file, &mut key, KEY_ALL_ACCESS.0, REG_PROCESS_APPKEY, None)
            };
            checked(loaded).expect("hive");
            Self(key)
        }
    }

    impl Drop for Hive {
        fn drop(&mut self) {
            // SAFETY: the key was opened by `new` and is closed once.
            unsafe { RegCloseKey(self.0) }.ok().ok();
        }
    }

    fn in_private_hives(name: &str, check: impl FnOnce(Registry)) {
        let dir = Scratch::new(name);
        let (machine, user) = (Hive::new(&dir, "machine"), Hive::new(&dir, "user"));
        check(Registry {
            machine: machine.0,
            user: user.0,
        });
    }

    fn command(root: HKEY) -> Option<String> {
        let bytes = read(root, RUN).expect("read")?;
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    #[test]
    fn the_app_starts_with_windows_only_while_asked() {
        in_private_hives("autostart", |registry| {
            assert_eq!(registry.enabled(), Ok(false));
            registry.enable(Path::new(EXE)).expect("enable");
            assert_eq!(registry.enabled(), Ok(true));
            let expected = format!("\"{EXE}\" --autostart\0");
            assert_eq!(command(registry.user), Some(expected));
            assert_eq!(command(registry.machine), None);
            registry.disable().expect("disable");
            assert_eq!(registry.enabled(), Ok(false));
            registry.disable().expect("nothing left to disable");
        });
    }

    #[test]
    fn enabling_again_lifts_the_refusal_of_the_task_manager() {
        in_private_hives("autostart-refused", |registry| {
            registry.enable(Path::new(EXE)).expect("enable");
            write(registry.user, APPROVED, REG_BINARY, &REFUSAL).expect("refuse");
            assert_eq!(registry.enabled(), Ok(false));
            registry.enable(Path::new(EXE)).expect("enable");
            assert_eq!(registry.enabled(), Ok(true));
        });
    }

    #[test]
    fn disabling_also_removes_the_entry_of_the_whole_machine() {
        in_private_hives("autostart-machine", |registry| {
            write(registry.machine, RUN, REG_SZ, &[0, 0]).expect("machine entry");
            assert_eq!(registry.enabled(), Ok(true));
            registry.disable().expect("disable");
            assert_eq!(registry.enabled(), Ok(false));
        });
    }

    #[test]
    fn a_refusal_left_by_an_old_entry_does_not_hide_the_new_one() {
        in_private_hives("autostart-old-refusal", |registry| {
            write(registry.machine, RUN, REG_SZ, &[0, 0]).expect("machine entry");
            write(registry.machine, APPROVED, REG_BINARY, &REFUSAL).expect("refuse");
            assert_eq!(registry.enabled(), Ok(false));
            registry.disable().expect("disable");
            registry.enable(Path::new(EXE)).expect("enable");
            assert_eq!(registry.enabled(), Ok(true));
        });
    }

    #[test]
    fn an_app_is_approved_until_the_task_manager_dates_its_refusal() {
        assert!(approved(None));
        assert!(approved(Some(&APPROVAL)));
        assert!(approved(Some(&[3, 0])));
        assert!(!approved(Some(&REFUSAL)));
    }

    #[test]
    fn the_entry_is_the_one_of_the_tauri_version() {
        let config = include_str!("../../../app/src-tauri/tauri.conf.json");
        // SAFETY: `VALUE` is a static string that ends with a zero.
        let name = unsafe { VALUE.to_string() }.expect("name");
        assert!(config.contains(&format!("\"productName\": \"{name}\"")));
    }

    #[test]
    fn a_missing_value_is_read_as_absent() {
        assert_eq!(
            read(HKEY_CURRENT_USER, w!("SOFTWARE\\PalaClips absent")),
            Ok(None)
        );
    }
}

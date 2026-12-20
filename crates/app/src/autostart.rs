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
const ROOTS: [HKEY; 2] = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER];

pub fn enabled() -> Result<bool> {
    let mut registered = false;
    for root in ROOTS {
        registered |= exists(root, RUN)?;
    }
    if !registered {
        return Ok(false);
    }
    for root in ROOTS {
        if !approved(read(root, APPROVED)?.as_deref()) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn set(enabled: bool) -> Result<()> {
    if !enabled {
        return delete(RUN);
    }
    let exe = std::env::current_exe()?;
    let command = HSTRING::from(format!("\"{}\" {ARGUMENT}", exe.display()));
    let mut bytes: Vec<u8> = command.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    bytes.extend([0, 0]);
    write(RUN, REG_SZ, &bytes)?;
    write(APPROVED, REG_BINARY, &APPROVAL)
}

fn approved(value: Option<&[u8]>) -> bool {
    value
        .and_then(<[u8]>::last_chunk::<8>)
        .is_none_or(|disabled_at| *disabled_at == [0; 8])
}

fn exists(root: HKEY, key: PCWSTR) -> Result<bool> {
    Ok(read(root, key)?.is_some())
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

fn write(key: PCWSTR, kind: REG_VALUE_TYPE, bytes: &[u8]) -> Result<()> {
    // SAFETY: `bytes` stays alive during the call and its exact length is given.
    checked(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE,
            kind.0,
            Some(bytes.as_ptr().cast()),
            bytes.len() as u32,
        )
    })
}

fn delete(key: PCWSTR) -> Result<()> {
    // SAFETY: both names are static strings.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, VALUE) } {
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
    use super::*;

    #[test]
    fn an_app_is_approved_until_the_task_manager_dates_its_refusal() {
        assert!(approved(None));
        assert!(approved(Some(&APPROVAL)));
        assert!(approved(Some(&[3, 0])));
        assert!(!approved(Some(&[3, 0, 0, 0, 9, 8, 7, 6, 5, 4, 3, 2])));
    }

    #[test]
    fn a_missing_value_is_read_as_absent() {
        assert_eq!(
            read(HKEY_CURRENT_USER, w!("SOFTWARE\\PalaClips absent")),
            Ok(None)
        );
    }
}

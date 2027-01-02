use std::path::Path;
use std::time::Duration;

use rsmpeg::ffi;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Shell::DROPFILES;

use crate::decode::{ffmpeg_error, open_input};
use crate::encode::write_thumbnail;
use crate::error::{EngineError, Result};

const CLIPBOARD_TRIES: usize = 10;
const NEXT_CLIPBOARD_TRY: Duration = Duration::from_millis(50);

pub fn thumbnail_from_file(clip: &Path, thumbnail: &Path) -> Result<()> {
    let mut input = open_input(clip)?;
    let video = input
        .streams()
        .iter()
        .position(|stream| stream.codecpar().codec_type == ffi::AVMEDIA_TYPE_VIDEO)
        .ok_or_else(|| EngineError::Read("no video track".into()))?;
    let parameters = input.streams()[video].codecpar().clone();
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        if packet.stream_index as usize == video && packet.flags & ffi::AV_PKT_FLAG_KEY as i32 != 0
        {
            return write_thumbnail(&parameters, &packet, thumbnail);
        }
    }
    Err(EngineError::Read("no keyframe".into()))
}

// Each path ends with a zero, and the list with one more.
fn dropped_files<P: AsRef<Path>>(paths: &[P]) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let names = paths.iter().flat_map(|path| {
        let name = path.as_ref().as_os_str().encode_wide();
        name.chain([0])
    });
    names.chain([0]).collect()
}

struct Clipboard;

impl Clipboard {
    // Another app may hold it for a moment, as a clipboard history does.
    fn open() -> windows::core::Result<Self> {
        // SAFETY: opened for this thread, and closed by `Clipboard`.
        with_patience(|| unsafe { OpenClipboard(None) }).map(|()| Self)
    }
}

fn with_patience<T, E>(
    mut open: impl FnMut() -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    for _ in 1..CLIPBOARD_TRIES {
        if let Ok(opened) = open() {
            return Ok(opened);
        }
        std::thread::sleep(NEXT_CLIPBOARD_TRY);
    }
    open()
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: only built after an OpenClipboard that succeeded on this thread.
        unsafe { CloseClipboard() }.ok();
    }
}

pub fn copy_files_to_clipboard<P: AsRef<Path>>(paths: &[P]) -> Result<()> {
    put_in_clipboard(&dropped_files(paths)).map_err(|error| EngineError::Clipboard(error.message()))
}

fn put_in_clipboard(wide: &[u16]) -> windows::core::Result<()> {
    let _clipboard = Clipboard::open()?;
    let header = size_of::<DROPFILES>();
    // SAFETY: allocates a movable global block owned by this function until the clipboard takes it.
    let memory: HGLOBAL = unsafe { GlobalAlloc(GMEM_MOVEABLE, header + wide.len() * 2) }?;
    // SAFETY: `memory` is a fresh block of `header + wide.len() * 2` bytes; the DROPFILES header and
    // the double-null-terminated wide paths are written inside it before unlocking.
    unsafe {
        let base = GlobalLock(memory).cast::<u8>();
        if base.is_null() {
            let error = windows::core::Error::from_thread();
            GlobalFree(Some(memory)).ok();
            return Err(error);
        }
        base.cast::<DROPFILES>().write(DROPFILES {
            pFiles: header as u32,
            fWide: true.into(),
            ..Default::default()
        });
        std::ptr::copy_nonoverlapping(wide.as_ptr(), base.add(header).cast::<u16>(), wide.len());
        GlobalUnlock(memory).ok();
    }
    // SAFETY: the clipboard is open; on success the system owns `memory`, otherwise it is freed here.
    unsafe {
        let placed = EmptyClipboard()
            .and_then(|()| SetClipboardData(u32::from(CF_HDROP.0), Some(HANDLE(memory.0))));
        if placed.is_err() {
            GlobalFree(Some(memory)).ok();
        }
        placed.map(|_| ())
    }
}

#[cfg(test)]
pub(super) fn files_listed(list: windows::Win32::UI::Shell::HDROP) -> Vec<std::ffi::OsString> {
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::UI::Shell::DragQueryFileW;

    // SAFETY: the caller holds the list for the whole call.
    let count = unsafe { DragQueryFileW(list, u32::MAX, None) };
    let name = |index| {
        let mut name = [0; 260];
        // SAFETY: as above, and Windows writes no more than the buffer holds.
        let length = unsafe { DragQueryFileW(list, index, Some(&mut name)) } as usize;
        std::ffi::OsString::from_wide(&name[..length])
    };
    (0..count).map(name).collect()
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::GetClipboardData;
    use windows::Win32::System::StationsAndDesktops::{
        CreateWindowStationW, GetProcessWindowStation, GetUserObjectInformationW,
        SetProcessWindowStation, UOI_NAME,
    };
    use windows::Win32::UI::Shell::HDROP;

    use super::*;

    const ALONE: &str = "PALACLIPS_TEST_OWN_CLIPBOARD";
    const WHOLE_STATION: u32 = 0x37F;

    fn station_name() -> String {
        let mut name = [0_u16; 64];
        // SAFETY: the buffer outlives the call, which is given its size in bytes.
        unsafe {
            let station = GetProcessWindowStation().expect("station");
            GetUserObjectInformationW(
                HANDLE(station.0),
                UOI_NAME,
                Some(name.as_mut_ptr().cast()),
                size_of_val(&name) as u32,
                None,
            )
            .expect("name");
        }
        let name = String::from_utf16_lossy(&name);
        name.trim_end_matches('\0').to_owned()
    }

    // A window station has its own clipboard: a process on another one leaves the clipboard of the desktop alone.
    #[test]
    fn copied_files_are_read_back_from_the_clipboard() {
        if std::env::var_os(ALONE).is_none() {
            let itself = std::env::current_exe().expect("test");
            let ended = std::process::Command::new(itself)
                .args([
                    "--exact",
                    "library::media::tests::copied_files_are_read_back_from_the_clipboard",
                ])
                .env(ALONE, "1")
                .output()
                .expect("started");
            let told = String::from_utf8_lossy(&ended.stdout);
            assert!(
                ended.status.success() && told.contains("1 passed"),
                "{told}"
            );
            return;
        }
        // SAFETY: nothing else runs in this process, which keeps the station until it ends.
        unsafe {
            let station = CreateWindowStationW(None, 0, WHOLE_STATION, None).expect("station");
            SetProcessWindowStation(station).expect("moved");
        }
        assert_ne!(station_name(), "WinSta0", "the clipboard of the desktop");
        // Another run may have left its own files there.
        let accented = format!(r"C:\clips\Été {}.mp4", std::process::id());
        let paths = [accented.as_str(), r"C:\clips\b.mp4"];
        copy_files_to_clipboard(&paths).expect("copied");
        let _clipboard = Clipboard::open().expect("open");
        // SAFETY: the clipboard is open and owns the list for the whole block.
        let list = unsafe { GetClipboardData(u32::from(CF_HDROP.0)) }.expect("files");
        assert_eq!(files_listed(HDROP(list.0)), paths);
    }

    #[test]
    fn a_clipboard_held_for_a_moment_is_asked_for_again_ten_times_at_most() {
        for (opens_at, answer) in [(1, Ok(1)), (3, Ok(3)), (10, Ok(10)), (11, Err(10))] {
            let mut asked = 0;
            let opened = with_patience(|| {
                asked += 1;
                if asked >= opens_at {
                    Ok(asked)
                } else {
                    Err(asked)
                }
            });
            assert_eq!(opened, answer);
        }
    }

    #[test]
    fn every_copied_file_is_listed_for_the_clipboard() {
        let listed = String::from_utf16(&dropped_files(&["C:\\a.mp4", "C:\\é.mp4"]));
        assert_eq!(listed.expect("utf-16"), "C:\\a.mp4\0C:\\é.mp4\0\0");
    }
}

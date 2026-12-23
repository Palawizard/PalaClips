use std::path::Path;

use rsmpeg::ffi;

use crate::decode::{ffmpeg_error, open_input};
use crate::encode::write_thumbnail;
use crate::error::{EngineError, Result};

pub fn thumbnail_from_file(clip: &Path, thumbnail: &Path) -> Result<()> {
    let mut input = open_input(clip)?;
    let video = input
        .streams()
        .iter()
        .position(|stream| stream.codecpar().codec_type == ffi::AVMEDIA_TYPE_VIDEO)
        .ok_or_else(|| EngineError::Read("aucune piste vidéo".into()))?;
    let parameters = input.streams()[video].codecpar().clone();
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        if packet.stream_index as usize == video && packet.flags & ffi::AV_PKT_FLAG_KEY as i32 != 0
        {
            return write_thumbnail(&parameters, &packet, thumbnail);
        }
    }
    Err(EngineError::Read("aucune image clé".into()))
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

pub fn copy_files_to_clipboard<P: AsRef<Path>>(paths: &[P]) -> Result<()> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::DROPFILES;

    let wide = dropped_files(paths);
    let header = size_of::<DROPFILES>();
    let clipboard_error = |error: windows::core::Error| {
        EngineError::Io(std::io::Error::other(format!(
            "presse-papiers : {}",
            error.message()
        )))
    };
    // SAFETY: allocates a movable global block owned by this function until the clipboard takes it.
    let memory: HGLOBAL =
        unsafe { GlobalAlloc(GMEM_MOVEABLE, header + wide.len() * 2) }.map_err(clipboard_error)?;
    // SAFETY: `memory` is a fresh block of `header + wide.len() * 2` bytes; the DROPFILES header and
    // the double-null-terminated wide paths are written inside it before unlocking.
    unsafe {
        let base = GlobalLock(memory).cast::<u8>();
        base.cast::<DROPFILES>().write(DROPFILES {
            pFiles: header as u32,
            fWide: true.into(),
            ..Default::default()
        });
        std::ptr::copy_nonoverlapping(wide.as_ptr(), base.add(header).cast::<u16>(), wide.len());
        GlobalUnlock(memory).ok();
    }
    // SAFETY: the clipboard is opened for this thread and closed before returning; on success the
    // system owns `memory`, otherwise it is freed here.
    unsafe {
        OpenClipboard(None).map_err(clipboard_error)?;
        let placed = EmptyClipboard()
            .and_then(|()| SetClipboardData(u32::from(CF_HDROP.0), Some(HANDLE(memory.0))))
            .map_err(clipboard_error);
        CloseClipboard().ok();
        if placed.is_err() {
            GlobalFree(Some(memory)).ok();
        }
        placed.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_copied_file_is_listed_for_the_clipboard() {
        let listed = String::from_utf16(&dropped_files(&["C:\\a.mp4", "C:\\é.mp4"]));
        assert_eq!(listed.expect("utf-16"), "C:\\a.mp4\0C:\\é.mp4\0\0");
    }
}

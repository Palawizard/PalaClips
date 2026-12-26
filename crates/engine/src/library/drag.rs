use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::DROPEFFECT_COPY;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName,
};
use windows::core::PCWSTR;

use crate::error::{EngineError, Result};

struct Item(*mut ITEMIDLIST);

impl Item {
    fn of(path: &Path) -> windows::core::Result<Self> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut item = std::ptr::null_mut();
        // SAFETY: `name` ends with a zero and lives through the call; `item` is freed by `Item`.
        unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut item, 0, None) }?;
        Ok(Self(item))
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        // SAFETY: given by SHParseDisplayName and freed once.
        unsafe { ILFree(Some(self.0)) };
    }
}

fn files_to_give(paths: &[PathBuf]) -> windows::core::Result<IDataObject> {
    let items: windows::core::Result<Vec<Item>> = paths.iter().map(|path| Item::of(path)).collect();
    let items = items?;
    let listed: Vec<*const ITEMIDLIST> = items.iter().map(|item| item.0.cast_const()).collect();
    // SAFETY: every list of `listed` is held by `items` until the shell has copied it.
    unsafe { SHCreateShellItemArrayFromIDLists(&listed)?.BindToHandler(None, &BHID_DataObject) }
}

// A move would take the clip out of its folder: https://learn.microsoft.com/windows/win32/com/dropeffect-constants
pub fn drag_files(paths: &[PathBuf]) -> Result<()> {
    let refused = |error: windows::core::Error| EngineError::Drag(error.message());
    let files = files_to_give(paths).map_err(refused)?;
    // SAFETY: called on the thread of the window, where OLE is started; the shell has its own source.
    unsafe { SHDoDragDrop(None, &files, None, DROPEFFECT_COPY) }.map_err(refused)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{CF_HDROP, OleInitialize, OleUninitialize, ReleaseStgMedium};
    use windows::Win32::UI::Shell::HDROP;

    use super::super::media::files_listed;
    use super::super::scratch;
    use super::*;

    #[test]
    fn dragged_files_are_offered_as_the_explorer_does() {
        let folder = scratch("drag", "offered");
        let paths = [folder.join("Jeu").join("Été 1.mp4"), folder.join("b.mp4")];
        for path in &paths {
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(path, b"clip").expect("file");
        }
        // SAFETY: OLE is started for this thread, and stopped once the files are let go.
        unsafe { OleInitialize(None) }.expect("ole");
        {
            let files = files_to_give(&paths).expect("files");
            let wanted = FORMATETC {
                cfFormat: CF_HDROP.0,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            // SAFETY: the medium holds the list until it is released.
            let found = unsafe {
                let mut medium = files.GetData(&wanted).expect("list");
                let found = files_listed(HDROP(medium.u.hGlobal.0));
                ReleaseStgMedium(&mut medium);
                found
            };
            // The temporary folder may have a short name, which Windows gives back in full.
            let real = |path: &Path| path.canonicalize().expect("file");
            let found: Vec<PathBuf> = found.iter().map(|path| real(path.as_ref())).collect();
            assert_eq!(found, paths.each_ref().map(|path| real(path)));
        }
        // SAFETY: pairs with the OleInitialize above.
        unsafe { OleUninitialize() };
        assert!(files_to_give(&[folder.join("gone.mp4")]).is_err());
        std::fs::remove_dir_all(&folder).ok();
    }
}

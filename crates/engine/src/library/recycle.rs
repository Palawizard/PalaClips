use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{E_ABORT, E_NOTIMPL};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NO_UI, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
    IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, SHFILEOPSTRUCTW, SHFileOperationW, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result as Answer, implement};

use crate::error::{EngineError, Result};

pub fn move_to_recycle_bin(path: &Path) -> Result<()> {
    let mut from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_mut_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    // SAFETY: `from` is a double-null-terminated wide path that outlives the call.
    let status = unsafe { SHFileOperationW(&mut operation) };
    if status != 0 || operation.fAnyOperationsAborted.as_bool() {
        return Err(not_recycled(format!("code {status}")));
    }
    Ok(())
}

// Where a file cannot be recycled, Windows deletes it for good without a word: this refuses instead.
pub fn recycle_or_refuse(path: &Path) -> Result<()> {
    // IFileOperation asks for a thread of its own kind: https://learn.microsoft.com/windows/win32/api/shobjidl_core/nn-shobjidl_core-ifileoperation
    std::thread::scope(|scope| {
        let recycling = scope.spawn(|| recycle_in_apartment(path));
        recycling
            .join()
            .unwrap_or_else(|_| Err(not_recycled("panic".to_owned())))
    })
}

fn not_recycled(why: String) -> EngineError {
    tracing::warn!(why, "échec de la Corbeille");
    EngineError::NotRecycled(why)
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: only built after a CoInitializeEx that succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

fn recycle_in_apartment(path: &Path) -> Result<()> {
    // SAFETY: called once on a thread that nothing else uses, and undone by `Apartment`.
    let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    entered
        .ok()
        .map_err(|error| not_recycled(error.to_string()))?;
    let _apartment = Apartment;
    let refused = Arc::new(AtomicBool::new(false));
    let recycled = recycle(path, OnlyRecycles(refused.clone()));
    if refused.load(Ordering::Relaxed) {
        return Err(EngineError::NoRecycleBin);
    }
    recycled.map_err(|error| not_recycled(error.to_string()))
}

fn recycle(path: &Path, guard: OnlyRecycles) -> Answer<()> {
    let guard: IFileOperationProgressSink = guard.into();
    // SAFETY: COM is ready on this thread and every argument outlives the calls.
    unsafe {
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        operation.SetOperationFlags(FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        operation.DeleteItem(&item, &guard)?;
        operation.PerformOperations()?;
        if operation.GetAnyOperationsAborted()?.as_bool() {
            return Err(E_ABORT.into());
        }
    }
    Ok(())
}

#[implement(IFileOperationProgressSink)]
struct OnlyRecycles(Arc<AtomicBool>);

type Name = PCWSTR;
type Item<'a> = Ref<'a, IShellItem>;

impl IFileOperationProgressSink_Impl for OnlyRecycles_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Item) -> Answer<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.0.store(true, Ordering::Relaxed);
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn PostDeleteItem(&self, _: u32, _: Item, _: HRESULT, _: Item) -> Answer<()> {
        Ok(())
    }

    fn StartOperations(&self) -> Answer<()> {
        Ok(())
    }

    fn FinishOperations(&self, _: HRESULT) -> Answer<()> {
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Item, _: &Name) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn PostRenameItem(&self, _: u32, _: Item, _: &Name, _: HRESULT, _: Item) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn PreMoveItem(&self, _: u32, _: Item, _: Item, _: &Name) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn PostMoveItem(&self, _: u32, _: Item, _: Item, _: &Name, _: HRESULT, _: Item) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn PreCopyItem(&self, _: u32, _: Item, _: Item, _: &Name) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn PostCopyItem(&self, _: u32, _: Item, _: Item, _: &Name, _: HRESULT, _: Item) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn PreNewItem(&self, _: u32, _: Item, _: &Name) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Item,
        _: &Name,
        _: &Name,
        _: u32,
        _: HRESULT,
        _: Item,
    ) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> Answer<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> Answer<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> Answer<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> Answer<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_windows_would_delete_for_good_is_refused() {
        for (flags, refuses) in [(0, true), (TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32, false)] {
            let refused = Arc::new(AtomicBool::new(false));
            let sink: IFileOperationProgressSink = OnlyRecycles(refused.clone()).into();
            // SAFETY: the sink lives until the end of this turn, and does not read the missing item.
            let answer = unsafe { sink.PreDeleteItem(flags, None) };
            assert_eq!(answer.is_err(), refuses, "{flags}");
            assert_eq!(refused.load(Ordering::Relaxed), refuses, "{flags}");
        }
    }
}

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW,
    GetWindowThreadProcessId, RegisterClassExW, SMTO_NORMAL, SendMessageTimeoutW, WM_COPYDATA,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_OVERLAPPED,
};
use windows::core::{PCWSTR, Result, w};

// Same names as the versions built with Tauri: an old and a new PalaClips never run together.
const MUTEX: PCWSTR = w!("com.palawi.palaclips-sim");
const CLASS: PCWSTR = w!("com.palawi.palaclips-sic");
const WINDOW: PCWSTR = w!("com.palawi.palaclips-siw");
const ARGUMENTS: usize = 1543;
const HANDOVER_TIMEOUT_MS: u32 = 10_000;

#[derive(Debug)]
pub enum Claim {
    First(Instance),
    HandedOver,
}

#[derive(Debug)]
pub struct Instance {
    mutex: HANDLE,
    window: HWND,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: both were created by `claim` on this thread and are released once.
        unsafe {
            if !self.window.is_invalid() {
                DestroyWindow(self.window).ok();
            }
            CloseHandle(self.mutex).ok();
        }
    }
}

pub fn claim() -> Result<Claim> {
    // SAFETY: creates a named mutex without owning it, closed by `Instance` or below.
    let mutex = unsafe { CreateMutexW(None, false, MUTEX) }?;
    // SAFETY: reads the error left by the call just above.
    let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mut instance = Instance {
        mutex,
        window: HWND::default(),
    };
    if taken && hand_over() {
        return Ok(Claim::HandedOver);
    }
    instance.window = listen()?;
    Ok(Claim::First(instance))
}

fn hand_over() -> bool {
    // SAFETY: both names are static strings.
    let Ok(window) = (unsafe { FindWindowW(CLASS, WINDOW) }) else {
        return false;
    };
    let mut process = 0;
    // SAFETY: `process` receives the identifier of the owner of the window.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if process != 0 {
        // SAFETY: lets the first instance bring its window to the front.
        unsafe { AllowSetForegroundWindow(process) }.ok();
    }
    let text = arguments();
    let data = COPYDATASTRUCT {
        dwData: ARGUMENTS,
        cbData: text.len() as u32,
        lpData: text.as_ptr().cast_mut().cast(),
    };
    // SAFETY: Windows copies `data` and `text`, alive until the call returns.
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&raw const data) as isize),
            SMTO_NORMAL,
            HANDOVER_TIMEOUT_MS,
            None,
        )
    };
    true
}

fn arguments() -> String {
    let folder = std::env::current_dir().unwrap_or_default();
    std::iter::once(folder.into_os_string())
        .chain(std::env::args_os())
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\0")
}

fn listen() -> Result<HWND> {
    // SAFETY: the class and the window only use static strings and `receive`.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(receive),
            hInstance: module.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            CLASS,
            WINDOW,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
    }
}

extern "system" fn receive(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_COPYDATA {
        crate::app::on_main_thread(crate::app::open_window);
        return LRESULT(1);
    }
    // SAFETY: forwards the message Windows just gave to this window.
    unsafe { DefWindowProcW(window, message, w, l) }
}

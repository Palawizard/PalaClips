pub use self::hand::{start, under_way};

#[cfg(not(test))]
mod hand {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    use palaclips_engine::EngineError;
    use palaclips_engine::library::drag_files;
    use slint::ComponentHandle;
    use slint::platform::WindowEvent;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{
        KillTimer, SendMessageW, SetTimer, WM_LBUTTONUP,
    };

    use crate::window::with_page;

    thread_local! {
        static FILES: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
        static UNDER_WAY: Cell<bool> = const { Cell::new(false) };
    }

    pub fn under_way() -> bool {
        UNDER_WAY.get()
    }

    // Holds the thread until the drop, so not from an event: https://learn.microsoft.com/windows/win32/api/shlobj_core/nf-shlobj_core-shdodragdrop
    pub fn start(files: Vec<PathBuf>) {
        FILES.set(files);
        // SAFETY: a timer of this thread without a window, stopped by its first call.
        if unsafe { SetTimer(None, 0, 0, Some(carry)) } == 0 {
            let error = windows::core::Error::from_thread();
            tracing::warn!(%error, "the drag of a clip could not start");
            let refused = EngineError::Drag(error.message()).localized();
            with_page(|page| page.gallery().tell(refused));
        }
    }

    extern "system" fn carry(_: HWND, _: u32, timer: usize, _: u32) {
        // SAFETY: Windows gives the id of the timer that `start` made on this thread.
        unsafe { KillTimer(None, timer) }.ok();
        let files = FILES.take();
        // SAFETY: only reads the state of the button as this thread knows it.
        let held = unsafe { GetKeyState(VK_LBUTTON.0.into()) } < 0;
        if files.is_empty() || !held || UNDER_WAY.replace(true) {
            return;
        }
        let_go();
        let dragged = drag_files(&files);
        UNDER_WAY.set(false);
        if let Err(error) = dragged {
            tracing::warn!(%error, "the drag of a clip failed");
            with_page(|page| page.gallery().tell(error.localized()));
        }
    }

    fn handle(window: &slint::Window) -> Option<HWND> {
        let asked = |window: &slint::winit_030::winit::window::Window| match window
            .window_handle()
            .ok()?
            .as_raw()
        {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
            _ => None,
        };
        window.with_winit_window(asked).flatten()
    }

    // The target of the drop gets the release of the button: the window would wait for it.
    fn let_go() {
        with_page(|page| {
            let window = page.ui().window();
            if let Some(handle) = handle(window) {
                // SAFETY: the window belongs to this thread, and the message carries no pointer.
                unsafe { SendMessageW(handle, WM_LBUTTONUP, Some(WPARAM(0)), Some(LPARAM(0))) };
            }
            if let Err(error) = window.dispatch_event_with_result(WindowEvent::PointerExited) {
                tracing::warn!(%error, "the pointer could not leave the window");
            }
        });
    }
}

#[cfg(test)]
thread_local! {
    pub static DRAGGED: std::cell::RefCell<Vec<Vec<std::path::PathBuf>>> = const { std::cell::RefCell::new(Vec::new()) };
    pub static UNDER_WAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// A test drops nothing on the desktop it runs on.
#[cfg(test)]
mod hand {
    use std::path::PathBuf;

    pub fn under_way() -> bool {
        super::UNDER_WAY.get()
    }

    pub fn start(files: Vec<PathBuf>) {
        super::DRAGGED.with_borrow_mut(|dragged| dragged.push(files));
    }
}

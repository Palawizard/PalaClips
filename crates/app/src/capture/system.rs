use palaclips_app_core::{AppCore, internal_error};
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::events::Localized;

use crate::icons::Pixels;
use crate::window;

pub enum Shown {
    Picture(Pixels),
    Unreadable,
    Closed,
}

pub type Frames = Box<dyn FnMut(Shown) + Send>;

// The window may close before its preview starts, or while it does: nobody would stop it any more.
pub fn start_for_the_window(
    core: &AppCore,
    target: &CaptureTarget,
    frames: Frames,
) -> Result<u32, Localized> {
    if !window::is_open() {
        return Err(internal_error());
    }
    let id = start_preview(core, target, frames)?;
    if !window::is_open() {
        stop_preview(core, id);
    }
    Ok(id)
}

#[cfg(not(test))]
fn start_preview(
    core: &AppCore,
    target: &CaptureTarget,
    mut frames: Frames,
) -> Result<u32, Localized> {
    use palaclips_engine::capture::{PreviewCapture, PreviewEvent};

    let mut told = false;
    let sink = Box::new(move |event| {
        frames(match event {
            PreviewEvent::Closed => Shown::Closed,
            PreviewEvent::Unreadable => Shown::Unreadable,
            PreviewEvent::Picture(jpeg) => match crate::icons::decoded(&jpeg, "jpg") {
                Some(pixels) => Shown::Picture(pixels),
                None => {
                    if !std::mem::replace(&mut told, true) {
                        tracing::warn!(bytes = jpeg.len(), "preview image can not be read");
                    }
                    Shown::Unreadable
                }
            },
        });
    });
    core.add_preview(PreviewCapture::start(target, sink)?)
}

#[cfg(not(test))]
pub fn stop_preview(core: &AppCore, id: u32) {
    core.stop_preview(id);
}

// A test must not capture the desktop it runs on.
#[cfg(test)]
pub use fake::{
    close_the_window_during_the_next_start, is_running, running_from_this_thread, start_preview,
    stop_preview,
};

#[cfg(test)]
mod fake {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use palaclips_app_core::MAX_PREVIEWS;

    use super::{AppCore, CaptureTarget, Frames, Localized};

    // Each window has its own thread for them.
    thread_local! {
        static CLOSES: Cell<bool> = const { Cell::new(false) };
        static MINE: RefCell<BTreeSet<u32>> = const { RefCell::new(BTreeSet::new()) };
    }

    static NEXT: AtomicU32 = AtomicU32::new(1);
    static RUNNING: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

    pub fn start_preview(_: &AppCore, _: &CaptureTarget, _: Frames) -> Result<u32, Localized> {
        if running_from_this_thread() >= MAX_PREVIEWS {
            return Err(Localized::new("too_many_previews"));
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        MINE.with_borrow_mut(|mine| mine.insert(id));
        RUNNING.lock().expect("previews").insert(id);
        if CLOSES.take() {
            crate::testing::main_thread::join(None);
        }
        Ok(id)
    }

    pub fn stop_preview(_: &AppCore, id: u32) {
        MINE.with_borrow_mut(|mine| mine.remove(&id));
        RUNNING.lock().expect("previews").remove(&id);
    }

    pub fn running_from_this_thread() -> usize {
        MINE.with_borrow(BTreeSet::len)
    }

    pub fn close_the_window_during_the_next_start() {
        CLOSES.set(true);
    }

    pub fn is_running(id: u32) -> bool {
        RUNNING.lock().expect("previews").contains(&id)
    }
}

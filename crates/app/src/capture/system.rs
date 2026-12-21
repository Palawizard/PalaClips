use palaclips_app_core::AppCore;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::events::Localized;

use crate::icons::Pixels;

pub type Frames = Box<dyn FnMut(Pixels) + Send>;

#[cfg(not(test))]
pub fn targets() -> Result<Vec<TargetInfo>, Localized> {
    Ok(palaclips_engine::capture::list_targets()?)
}

#[cfg(not(test))]
pub fn start_preview(
    core: &AppCore,
    target: &CaptureTarget,
    mut frames: Frames,
) -> Result<u32, Localized> {
    use palaclips_engine::capture::PreviewCapture;

    let sink = Box::new(move |jpeg: Vec<u8>| {
        if let Some(pixels) = crate::icons::decoded(&jpeg, "jpg") {
            frames(pixels);
        }
    });
    core.add_preview(PreviewCapture::start(target, sink)?)
}

#[cfg(not(test))]
pub fn icon(process_id: u32) -> Option<Pixels> {
    let png = palaclips_engine::capture::app_icon(process_id)?;
    crate::icons::decoded(&png, "png")
}

// A test must not capture the desktop it runs on.
#[cfg(test)]
pub fn targets() -> Result<Vec<TargetInfo>, Localized> {
    Ok(Vec::new())
}

#[cfg(test)]
pub fn start_preview(_: &AppCore, _: &CaptureTarget, _: Frames) -> Result<u32, Localized> {
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(1);
    Ok(NEXT.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
pub fn icon(_: u32) -> Option<Pixels> {
    None
}

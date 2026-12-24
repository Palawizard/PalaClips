use palaclips_engine::capture::TargetInfo;
use palaclips_engine::events::Localized;
use palaclips_engine::sources::AppSession;

use crate::icons::Pixels;

#[cfg(not(test))]
pub fn targets() -> Result<Vec<TargetInfo>, Localized> {
    Ok(palaclips_engine::capture::list_targets()?)
}

#[cfg(not(test))]
pub fn sessions() -> Result<Vec<AppSession>, Localized> {
    Ok(palaclips_engine::sources::app_sessions()?)
}

#[cfg(not(test))]
pub fn icon(process_id: u32) -> Option<Pixels> {
    let png = palaclips_engine::capture::app_icon(process_id)?;
    crate::icons::decoded(&png, "png")
}

#[cfg(not(test))]
pub fn apps_are_light() -> bool {
    palaclips_engine::taskbar::apps_are_light()
}

// A test must not depend on what is open nor on what plays on the desktop it runs on.
#[cfg(test)]
pub fn targets() -> Result<Vec<TargetInfo>, Localized> {
    Ok(Vec::new())
}

#[cfg(test)]
pub fn sessions() -> Result<Vec<AppSession>, Localized> {
    Ok(Vec::new())
}

#[cfg(test)]
thread_local! {
    pub static LIGHT_APPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub fn apps_are_light() -> bool {
    LIGHT_APPS.get()
}

#[cfg(test)]
static ICONS_ASKED: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub fn icon(process_id: u32) -> Option<Pixels> {
    ICONS_ASKED.lock().expect("icons").push(process_id);
    None
}

#[cfg(test)]
pub fn icons_asked(processes: std::ops::RangeInclusive<u32>) -> Vec<u32> {
    let asked = ICONS_ASKED.lock().expect("icons");
    let asked = asked.iter().filter(|asked| processes.contains(asked));
    asked.copied().collect()
}

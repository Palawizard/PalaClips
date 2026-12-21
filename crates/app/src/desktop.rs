use palaclips_engine::capture::TargetInfo;
use palaclips_engine::events::Localized;

use crate::icons::Pixels;

#[cfg(not(test))]
pub fn targets() -> Result<Vec<TargetInfo>, Localized> {
    Ok(palaclips_engine::capture::list_targets()?)
}

#[cfg(not(test))]
pub fn icon(process_id: u32) -> Option<Pixels> {
    let png = palaclips_engine::capture::app_icon(process_id)?;
    crate::icons::decoded(&png, "png")
}

// A test must not depend on what is open on the desktop it runs on.
#[cfg(test)]
pub fn targets() -> Result<Vec<TargetInfo>, Localized> {
    Ok(Vec::new())
}

#[cfg(test)]
pub fn icon(_: u32) -> Option<Pixels> {
    None
}

use palaclips_engine::events::Localized;
use palaclips_engine::sources::{AppSession, AudioDevice};

#[cfg(not(test))]
pub fn sessions() -> Result<Vec<AppSession>, Localized> {
    Ok(palaclips_engine::sources::app_sessions()?)
}

#[cfg(not(test))]
pub fn devices(input: bool) -> Result<Vec<AudioDevice>, Localized> {
    Ok(palaclips_engine::sources::audio_devices(input)?)
}

// A test must not depend on the sound devices nor on what plays on the machine it runs on.
#[cfg(test)]
pub fn sessions() -> Result<Vec<AppSession>, Localized> {
    Ok(Vec::new())
}

#[cfg(test)]
pub fn devices(_: bool) -> Result<Vec<AudioDevice>, Localized> {
    Ok(Vec::new())
}

use palaclips_engine::events::Localized;
use palaclips_engine::sources::AudioDevice;

#[cfg(not(test))]
pub fn devices(input: bool) -> Result<Vec<AudioDevice>, Localized> {
    Ok(palaclips_engine::sources::audio_devices(input)?)
}

// A test must not depend on the sound devices of the machine it runs on.
#[cfg(test)]
pub fn devices(_: bool) -> Result<Vec<AudioDevice>, Localized> {
    Ok(Vec::new())
}

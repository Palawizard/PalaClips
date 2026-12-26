use palaclips_engine::events::Localized;
use palaclips_engine::sources::AudioDevice;

#[cfg(not(test))]
pub fn devices(input: bool) -> Result<Vec<AudioDevice>, Localized> {
    Ok(palaclips_engine::sources::audio_devices(input)?)
}

#[cfg(not(test))]
pub fn running_programs() -> Result<Vec<String>, Localized> {
    let processes = palaclips_engine::sources::recent_processes()?;
    Ok(processes.iter().map(|one| one.exe_name.clone()).collect())
}

// Nor on the programs that are open there.
#[cfg(test)]
pub fn running_programs() -> Result<Vec<String>, Localized> {
    Ok(Vec::new())
}

#[cfg(test)]
thread_local! {
    static PLUGGED: std::cell::RefCell<Result<Vec<AudioDevice>, Localized>> = const { std::cell::RefCell::new(Ok(Vec::new())) };
}

// A test must not depend on the sound devices of the machine it runs on.
#[cfg(test)]
pub fn devices(_: bool) -> Result<Vec<AudioDevice>, Localized> {
    PLUGGED.with_borrow(Clone::clone)
}

// Asked from the worker that will list them.
#[cfg(test)]
pub fn plug(devices: Result<Vec<AudioDevice>, Localized>) {
    PLUGGED.set(devices);
}

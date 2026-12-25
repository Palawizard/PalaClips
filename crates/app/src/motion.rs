use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
use windows::core::BOOL;

pub fn allowed() -> bool {
    let mut animated = BOOL(1);
    // SAFETY: `animated` receives the BOOL this parameter is documented to write.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animated).cast()),
            Default::default(),
        )
    };
    if let Err(error) = read {
        tracing::debug!(%error, "the animation setting can not be read");
    }
    animated.as_bool()
}

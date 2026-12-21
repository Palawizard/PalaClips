use palaclips_engine::taskbar;
use tauri::image::Image;
use tauri::include_image;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

struct Icons {
    small: Image<'static>,
    medium: Image<'static>,
    large: Image<'static>,
    window: Image<'static>,
}

const DARK: Icons = Icons {
    small: include_image!("icons/theme/dark-16.png"),
    medium: include_image!("icons/theme/dark-24.png"),
    large: include_image!("icons/theme/dark-32.png"),
    window: include_image!("icons/theme/dark-48.png"),
};
const LIGHT: Icons = Icons {
    small: include_image!("icons/theme/light-16.png"),
    medium: include_image!("icons/theme/light-24.png"),
    large: include_image!("icons/theme/light-32.png"),
    window: include_image!("icons/theme/light-48.png"),
};

impl Icons {
    fn current() -> Self {
        Self::on(taskbar::is_light())
    }

    fn on(light_taskbar: bool) -> Self {
        if light_taskbar { LIGHT } else { DARK }
    }

    fn for_tray(self, side: i32) -> Image<'static> {
        match side {
            ..=16 => self.small,
            17..=24 => self.medium,
            _ => self.large,
        }
    }
}

pub fn tray() -> Image<'static> {
    // SAFETY: reads a system metric, without any pointer.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) };
    Icons::current().for_tray(side)
}

pub fn window() -> Image<'static> {
    Icons::current().window
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_icon_is_never_smaller_than_the_space_up_to_32_pixels() {
        for icons in [|| DARK, || LIGHT] {
            for (side, drawn) in [(16, 16), (20, 24), (24, 24), (28, 32), (32, 32), (40, 32)] {
                let icon = icons().for_tray(side);
                assert_eq!((icon.width(), icon.height()), (drawn, drawn));
            }
            assert_eq!(icons().window.width(), 48);
        }
    }

    #[test]
    fn a_light_taskbar_gets_the_lighter_icon() {
        let brightness = |light| {
            let icon = Icons::on(light).for_tray(32);
            let pixels = icon.rgba().chunks_exact(4);
            pixels
                .map(|pixel| (u64::from(pixel[0]) + u64::from(pixel[1])) * u64::from(pixel[3]))
                .sum::<u64>()
        };
        assert!(brightness(true) > brightness(false));
    }
}

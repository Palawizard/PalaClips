use palaclips_app_core::tray::TrayLook;
use palaclips_engine::taskbar;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

const RECORDING_DOT: Rgba8Pixel = Rgba8Pixel::new(0xe5, 0x2b, 0x2b, 0xff);

const DISARMED_OPACITY: f32 = 0.45;

struct Icons {
    small: &'static [u8],
    medium: &'static [u8],
    large: &'static [u8],
    window: &'static [u8],
}

macro_rules! icons {
    ($theme:literal) => {
        Icons {
            small: icons!($theme, "16"),
            medium: icons!($theme, "24"),
            large: icons!($theme, "32"),
            window: icons!($theme, "48"),
        }
    };
    ($theme:literal, $side:literal) => {
        include_bytes!(concat!("../icons/theme/", $theme, "-", $side, ".png"))
    };
}

const DARK: Icons = icons!("dark");
const LIGHT: Icons = icons!("light");

impl Icons {
    fn current() -> &'static Self {
        Self::on(taskbar::is_light())
    }

    fn on(light_taskbar: bool) -> &'static Self {
        if light_taskbar { &LIGHT } else { &DARK }
    }

    fn for_tray(&self, side: i32) -> &'static [u8] {
        match side {
            ..=16 => self.small,
            17..=24 => self.medium,
            _ => self.large,
        }
    }
}

fn decode(png: &[u8]) -> Option<Pixels> {
    decoded(png, "png")
}

pub fn decoded(bytes: &[u8], format: &str) -> Option<Pixels> {
    Image::load_from_data(bytes, Some(format)).ok()?.to_rgba8()
}

pub fn tray(look: TrayLook) -> Option<Pixels> {
    // SAFETY: reads a system metric, without any pointer.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let mut pixels = decode(Icons::current().for_tray(side))?;
    match look {
        TrayLook::Disarmed => dim(&mut pixels),
        TrayLook::Armed => {}
        TrayLook::Recording => add_recording_dot(&mut pixels),
    }
    Some(pixels)
}

pub fn window() -> Image {
    Image::load_from_data(Icons::current().window, Some("png")).unwrap_or_default()
}

fn dim(pixels: &mut Pixels) {
    for pixel in pixels.make_mut_slice() {
        pixel.a = (f32::from(pixel.a) * DISARMED_OPACITY) as u8;
    }
}

fn add_recording_dot(pixels: &mut Pixels) {
    let (width, height) = (pixels.width(), pixels.height());
    let radius = width.min(height) as f32 * 0.24;
    let center = (width as f32 - radius - 1.0, height as f32 - radius - 1.0);
    for (index, pixel) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (index as u32 % width, index as u32 / width);
        let distance = (x as f32 + 0.5 - center.0).hypot(y as f32 + 0.5 - center.1);
        if distance <= radius {
            *pixel = RECORDING_DOT;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_icon_is_never_smaller_than_the_space_up_to_32_pixels() {
        for icons in [&DARK, &LIGHT] {
            for (side, drawn) in [(16, 16), (20, 24), (24, 24), (28, 32), (32, 32), (40, 32)] {
                let icon = decode(icons.for_tray(side)).expect("icon");
                assert_eq!((icon.width(), icon.height()), (drawn, drawn));
            }
            assert_eq!(decode(icons.window).expect("icon").width(), 48);
        }
    }

    #[test]
    fn the_tray_icon_tells_the_replay_disarmed_armed_and_recording_apart() {
        let icon = |look| tray(look).expect("icon");
        let opacity = |pixels: &Pixels| -> u64 {
            pixels
                .as_slice()
                .iter()
                .map(|pixel| u64::from(pixel.a))
                .sum()
        };
        let armed = icon(TrayLook::Armed);
        assert!(opacity(&icon(TrayLook::Disarmed)) < opacity(&armed));
        assert_ne!(icon(TrayLook::Recording).as_slice(), armed.as_slice());
    }

    #[test]
    fn a_light_taskbar_gets_the_lighter_icon() {
        let brightness = |light| {
            let icon = decode(Icons::on(light).for_tray(32)).expect("icon");
            let pixels = icon.as_slice().iter();
            pixels
                .map(|pixel| (u64::from(pixel.r) + u64::from(pixel.g)) * u64::from(pixel.a))
                .sum::<u64>()
        };
        assert!(brightness(true) > brightness(false));
    }

    #[test]
    fn the_icon_of_a_disarmed_replay_is_the_same_one_dimmed() {
        let armed = decode(DARK.for_tray(32)).expect("icon");
        let mut disarmed = armed.clone();
        dim(&mut disarmed);
        let center = 16 * 32 + 16;
        let (before, after) = (armed.as_slice()[center], disarmed.as_slice()[center]);
        assert_eq!((before.r, before.g, before.b), (after.r, after.g, after.b));
        assert!(after.a < before.a / 2 && after.a > 0);
    }

    #[test]
    fn the_recording_icon_keeps_the_size_and_adds_a_red_dot() {
        let mut pixels = Pixels::new(32, 32);
        add_recording_dot(&mut pixels);
        assert_eq!((pixels.width(), pixels.height()), (32, 32));
        assert_eq!(pixels.as_slice()[26 * 32 + 26], RECORDING_DOT);
        assert_eq!(pixels.as_slice()[0], Rgba8Pixel::default());
    }
}

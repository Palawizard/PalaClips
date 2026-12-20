use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{PhysicalSize, PlatformError, Rgb8Pixel};

const WIDTH: u32 = 1180;
const HEIGHT: u32 = 1600;

struct Headless {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
}

pub struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
}

impl Screen {
    pub fn send(&self, event: WindowEvent) {
        self.window.dispatch_event(event);
    }

    pub fn moves(&self) -> bool {
        let first = self.picture();
        self.after(1000) != first
    }

    pub fn after(&self, ms: u64) -> Vec<Rgb8Pixel> {
        self.clock.set(self.clock.get() + Duration::from_millis(ms));
        self.picture()
    }

    fn picture(&self) -> Vec<Rgb8Pixel> {
        self.window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
        slint::platform::update_timers_and_animations();
        self.window.request_redraw();
        let mut pixels = vec![Rgb8Pixel::default(); (WIDTH * HEIGHT) as usize];
        let drawn = self.window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, WIDTH as usize);
        });
        assert!(drawn, "window not shown");
        pixels
    }
}

pub fn draw_without_a_screen() -> Screen {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::ZERO));
    let platform = Headless {
        window: window.clone(),
        clock: clock.clone(),
    };
    slint::platform::set_platform(Box::new(platform)).expect("platform");
    Screen { window, clock }
}

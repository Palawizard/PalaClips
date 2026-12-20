use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::private_unstable_api::re_exports::{FocusReason, ItemRc, WindowInner};
use slint::{PhysicalSize, PlatformError, Rgb8Pixel};

pub const WIDTH: u32 = 1180;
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

    pub fn after(&self, ms: u64) -> Vec<Rgb8Pixel> {
        self.clock.set(self.clock.get() + Duration::from_millis(ms));
        self.picture()
    }

    fn picture(&self) -> Vec<Rgb8Pixel> {
        let size = PhysicalSize::new(WIDTH, HEIGHT);
        if self.window.size() != size {
            self.window.set_size(size);
        }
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

fn children(item: &ItemRc) -> impl Iterator<Item = ItemRc> {
    std::iter::successors(item.first_child(), ItemRc::next_sibling)
}

pub fn read_below(item: &ItemRc) -> Vec<ItemRc> {
    let below = children(item).flat_map(|child| {
        let deeper = read_below(&child);
        child
            .is_accessible()
            .then_some(child)
            .into_iter()
            .chain(deeper)
    });
    below.collect()
}

fn is_read_as(focused: &ItemRc, control: &ItemRc) -> bool {
    focused == control
        || children(control).any(|child| !child.is_accessible() && is_read_as(focused, &child))
}

pub fn has_focus(window: &WindowInner, control: &ItemRc) -> bool {
    let focused = window.focus_item.borrow().upgrade();
    focused.is_some_and(|focused| is_read_as(&focused, control))
}

fn in_window(item: &ItemRc) -> (f32, f32) {
    let place = item.geometry();
    let top = item.map_to_window(place.origin).y;
    (top, top + place.size.height)
}

fn around(item: &ItemRc, wanted: &ItemRc) -> Option<Vec<ItemRc>> {
    if item == wanted {
        return Some(Vec::new());
    }
    let mut found = children(item).find_map(|child| around(&child, wanted))?;
    found.push(item.clone());
    Some(found)
}

pub fn is_whole(window: &WindowInner, item: &ItemRc) -> bool {
    let (top, bottom) = in_window(item);
    let around = around(&ItemRc::new_root(window.component()), item).expect("item on the page");
    around
        .iter()
        .map(in_window)
        .all(|(first, last)| first <= top && bottom <= last)
}

// The same request as the one of a screen reader.
pub fn ask_focus(window: &WindowInner, control: &ItemRc) -> bool {
    window.set_focus_item(control, true, FocusReason::PointerClick);
    has_focus(window, control)
}

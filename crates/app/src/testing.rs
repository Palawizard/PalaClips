use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use palaclips_app_core::AppEvent;
use palaclips_app_core::testing::TestApp;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::events::{EngineEvent, EngineState};
use palaclips_engine::sources::AppSession;
use slint::platform::software_renderer::{
    LineBufferProvider, MinimalSoftwareWindow, RepaintBufferType, SoftwareRenderer,
};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::private_unstable_api::re_exports::{
    AccessibleRole, AccessibleStringProperty, FocusReason, ItemRc, SupportedAccessibilityAction,
    WindowInner,
};
use slint::{
    ComponentHandle, Global, LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel, SharedString,
};

use crate::page::Page;
use crate::ui::{Footer, Place, Shell};

mod fit;
pub use fit::LANGUAGES;
mod states;

pub use states::{LostStates, has_its_own_id};

pub const WIDTH: u32 = 1180;
const ROUNDING: f32 = 0.01;
const TALL: PhysicalSize = PhysicalSize {
    width: WIDTH,
    height: 1600,
};

// Stands for the event loop: what a thread sends back to the window waits here for the test to run it.
pub mod main_thread {
    use std::cell::RefCell;
    use std::sync::mpsc::{Receiver, Sender, channel};

    type Job = Box<dyn FnOnce() + Send>;

    thread_local! {
        static HOME: RefCell<Option<Sender<Job>>> = const { RefCell::new(None) };
        static INBOX: RefCell<Option<Receiver<Job>>> = const { RefCell::new(None) };
    }

    pub fn open() {
        let (home, inbox) = channel();
        HOME.set(Some(home));
        INBOX.set(Some(inbox));
    }

    pub fn home() -> Option<Sender<Job>> {
        HOME.with_borrow(Clone::clone)
    }

    pub fn join(home: Option<Sender<Job>>) {
        HOME.set(home);
    }

    pub fn is_known() -> bool {
        HOME.with_borrow(Option::is_some)
    }

    pub fn post(job: Job) -> bool {
        HOME.with_borrow(|home| home.as_ref().is_some_and(|home| home.send(job).is_ok()))
    }

    pub fn run() {
        let next = || INBOX.with_borrow(|inbox| inbox.as_ref()?.try_recv().ok());
        while let Some(job) = next() {
            job();
        }
    }
}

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

struct Unpainted;

impl LineBufferProvider for Unpainted {
    type TargetPixel = Rgb8Pixel;

    fn process_line(
        &mut self,
        _line: usize,
        _range: std::ops::Range<usize>,
        _paint: impl FnOnce(&mut [Rgb8Pixel]),
    ) {
    }
}

pub struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
    size: Cell<PhysicalSize>,
}

impl Screen {
    pub fn send(&self, event: WindowEvent) {
        self.window.dispatch_event(event);
    }

    pub fn resize(&self, width: u32, height: u32) {
        self.size.set(PhysicalSize::new(width, height));
        self.pass(1000);
    }

    pub fn after(&self, ms: u64) -> Vec<Rgb8Pixel> {
        self.advance(ms);
        self.paint()
    }

    // Painting is most of the cost of a drawing, and only some tests look at the pixels.
    pub fn pass(&self, ms: u64) {
        self.advance(ms);
        self.draw(|renderer| {
            renderer.render_by_line(Unpainted);
        });
    }

    fn paint(&self) -> Vec<Rgb8Pixel> {
        let size = self.size.get();
        let mut pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        self.draw(|renderer| {
            renderer.render(&mut pixels, size.width as usize);
        });
        pixels
    }

    fn advance(&self, ms: u64) {
        self.clock.set(self.clock.get() + Duration::from_millis(ms));
        let size = self.size.get();
        if self.window.size() != size {
            self.window.set_size(size);
        }
        slint::platform::update_timers_and_animations();
    }

    fn draw(&self, render: impl FnOnce(&SoftwareRenderer)) {
        self.window.request_redraw();
        assert!(self.window.draw_if_needed(render), "window not shown");
    }

    // The page is painted as the test leaves it: one that can not be painted fails its tests.
    fn leave(&self) {
        let shown = WindowInner::from_pub(self.window.window()).try_component();
        if shown.is_some() && !std::thread::panicking() {
            self.paint();
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.leave();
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
    main_thread::open();
    Screen {
        window,
        clock,
        size: Cell::new(TALL),
    }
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

pub fn read_in(window: &WindowInner) -> Vec<ItemRc> {
    read_below(&ItemRc::new_root(window.component()))
}

pub fn label(item: &ItemRc) -> String {
    let label = item.accessible_string_property(AccessibleStringProperty::Label);
    label.unwrap_or_default().into()
}

pub fn read_without_a_role(window: &WindowInner) -> Vec<String> {
    let read = read_in(window).into_iter();
    read.filter(|item| item.accessible_role() == AccessibleRole::None)
        .map(|item| label(&item))
        .collect()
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
    let root = ItemRc::new_root(window.component());
    let around = around(&root, item).expect("item on the page");
    around
        .iter()
        .filter(|item| **item == root || item.borrow().as_ref().clips_children())
        .map(in_window)
        .all(|(first, last)| first <= top + ROUNDING && bottom <= last + ROUNDING)
}

pub fn is_enabled(item: &ItemRc) -> bool {
    let enabled = item.accessible_string_property(AccessibleStringProperty::Enabled);
    enabled.is_none_or(|enabled| enabled == "true")
}

// Windows offers a screen reader to open such a control, and no longer to press it.
fn opens_when_asked(item: &ItemRc) -> bool {
    let expandable = item.accessible_string_property(AccessibleStringProperty::Expandable);
    expandable.is_none_or(|expandable| expandable != "true")
        || item
            .supported_accessibility_actions()
            .contains(SupportedAccessibilityAction::Expand)
}

// The same request as the one of a screen reader.
pub fn ask_focus(window: &WindowInner, control: &ItemRc) -> bool {
    window.set_focus_item(control, true, FocusReason::PointerClick);
    has_focus(window, control)
}

pub fn session(name: &str, peak: f32) -> AppSession {
    AppSession {
        exe_name: format!("{name}.exe"),
        app_name: name.into(),
        process_id: 7,
        peak,
    }
}

pub fn window_of(name: &str, process_id: u32) -> TargetInfo {
    TargetInfo::Window {
        exe_name: format!("{name}.exe"),
        app_name: name.into(),
        title: name.into(),
        process_id,
        width: 1280,
        height: 720,
        minimized: false,
    }
}

pub fn state_changed(state: EngineState) -> EngineEvent {
    EngineEvent::StateChanged { state }
}

// Where the mouse has to be: a share of the width and of the height of an item.
pub fn inside(item: &ItemRc, across: f32, down: f32) -> (f32, f32) {
    let place = item.geometry();
    let origin = item.map_to_window(place.origin);
    (
        origin.x + place.size.width * across,
        origin.y + place.size.height * down,
    )
}

const CONTROLS: [AccessibleRole; 10] = [
    AccessibleRole::Button,
    AccessibleRole::Checkbox,
    AccessibleRole::Combobox,
    AccessibleRole::ListItem,
    AccessibleRole::RadioButton,
    AccessibleRole::Slider,
    AccessibleRole::Spinbox,
    AccessibleRole::Switch,
    AccessibleRole::Tab,
    AccessibleRole::TextInput,
];

// The tests of a page add what is theirs to it.
pub struct Opened {
    pub page: Rc<Page>,
    pub screen: Screen,
}

// The page goes away before the screen does.
impl Drop for Opened {
    fn drop(&mut self) {
        self.screen.leave();
        crate::updates::set_in_a_test(None);
        crate::window::forget_in_a_test();
    }
}

impl Opened {
    pub fn at(app: &TestApp, place: Place) -> Self {
        app.core.finish_onboarding().expect("onboarded");
        let opened = Self::first_launch(app);
        Shell::get(opened.page.ui()).invoke_open_view(place);
        opened.resize(WIDTH, 760);
        opened
    }

    // What the window opens on, the assistant when it was never finished.
    pub fn first_launch(app: &TestApp) -> Self {
        let screen = draw_without_a_screen();
        let page = Page::new(&app.core).expect("page");
        crate::window::listen(&page);
        page.ui().show().expect("show");
        let opened = Self { page, screen };
        opened.resize(WIDTH, 760);
        opened
    }

    // Another window of the same app, once this one is closed.
    pub fn reopen(&mut self, app: &TestApp, place: Place) {
        self.start_again(app);
        Shell::get(self.page.ui()).invoke_open_view(place);
        self.work_done();
    }

    pub fn start_again(&mut self, app: &TestApp) {
        crate::window::forget_in_a_test();
        self.page = Page::new(&app.core).expect("page");
        crate::window::listen(&self.page);
        self.page.ui().show().expect("show");
        self.settle();
    }

    pub fn resize(&self, width: u32, height: u32) {
        self.screen.resize(width, height);
        self.settle();
    }

    // What changed after a drawing is only drawn by the next one.
    pub fn settle(&self) {
        for _ in 0..3 {
            self.screen.pass(1);
        }
    }

    // Waits for what the worker was given, then lets its answers reach the page.
    // Twice: the answer to a first task may ask for another one, as when a quota is saved once checked.
    pub fn work_done(&self) {
        self.settle();
        for _ in 0..2 {
            for worker in [&*self.page.worker(), self.page.compress().files()] {
                assert!(worker.wait(Duration::from_secs(20)));
            }
            main_thread::run();
            self.settle();
        }
    }

    pub fn window(&self) -> &WindowInner {
        WindowInner::from_pub(self.page.ui().window())
    }

    pub fn footer(&self) -> Footer<'_> {
        Footer::get(self.page.ui())
    }

    pub fn hold(&self, held: &[Key], text: impl Into<SharedString>) {
        let text = text.into();
        let send = |event| self.screen.send(event);
        for key in held {
            send(WindowEvent::KeyPressed {
                text: (*key).into(),
            });
        }
        send(WindowEvent::KeyPressed { text: text.clone() });
        send(WindowEvent::KeyReleased { text });
        for key in held {
            send(WindowEvent::KeyReleased {
                text: (*key).into(),
            });
        }
        self.settle();
    }

    pub fn press(&self, text: impl Into<SharedString>) {
        self.hold(&[], text);
    }

    pub fn type_over(&self, text: &str) {
        self.hold(&[Key::Control], "a");
        for letter in text.chars() {
            self.press(letter);
        }
    }

    pub fn click(&self, (x, y): (f32, f32), button: PointerEventButton) {
        let position = LogicalPosition::new(x, y);
        for event in [
            WindowEvent::PointerMoved { position },
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            self.screen.send(event);
        }
        self.settle();
    }

    pub fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        let button = PointerEventButton::Left;
        let at = |(x, y)| LogicalPosition::new(x, y);
        for event in [
            WindowEvent::PointerMoved { position: at(from) },
            WindowEvent::PointerPressed {
                position: at(from),
                button,
            },
            WindowEvent::PointerMoved { position: at(to) },
            WindowEvent::PointerReleased {
                position: at(to),
                button,
            },
        ] {
            self.screen.send(event);
        }
        self.settle();
    }

    pub fn receive(&self, event: EngineEvent) {
        self.page.receive(AppEvent::Engine(event));
        self.settle();
    }

    pub fn arm(&self, app: &TestApp) {
        app.receive(state_changed(EngineState::ReplayArmed));
        self.believe_armed();
    }

    // The engine stays off: what the page saves is not refused by a restart.
    pub fn believe_armed(&self) {
        self.receive(state_changed(EngineState::ReplayArmed));
    }

    pub fn items(&self, role: AccessibleRole) -> Vec<ItemRc> {
        let read = read_in(self.window()).into_iter();
        read.filter(|item| item.accessible_role() == role).collect()
    }

    // Down the page then up again, the way a screen reader goes from one to the next.
    pub fn reach_every_control(&self) -> usize {
        let mut controls = read_in(self.window());
        controls.retain(|item| CONTROLS.contains(&item.accessible_role()));
        for control in controls.iter().chain(controls.iter().rev()) {
            assert!(ask_focus(self.window(), control), "{}", label(control));
            self.settle();
            assert!(is_whole(self.window(), control), "{}", label(control));
            assert!(has_its_own_id(control), "{}", label(control));
            assert!(opens_when_asked(control), "{}", label(control));
        }
        controls.len()
    }

    #[track_caller]
    pub fn click_on(&self, role: AccessibleRole, start: &str) {
        let item = self.item(role, start);
        assert!(ask_focus(self.window(), &item), "{start}");
        self.settle();
        let place = inside(&self.item(role, start), 0.5, 0.5);
        self.click(place, PointerEventButton::Left);
    }

    pub fn pick(&self, list: &str, choice: &str) {
        self.click_on(AccessibleRole::Combobox, list);
        let row = self.item(AccessibleRole::ListItem, choice);
        self.click(inside(&row, 0.5, 0.5), PointerEventButton::Left);
    }

    #[track_caller]
    pub fn assert_focus(&self, role: AccessibleRole, start: &str) {
        let control = self.item(role, start);
        assert!(has_focus(self.window(), &control), "{start} has no focus");
        assert!(is_whole(self.window(), &control), "{start} is cut");
    }

    // The page under a box may have a control of the same name: it is disabled meanwhile.
    pub fn item(&self, role: AccessibleRole, start: &str) -> ItemRc {
        let named = |item: &ItemRc| label(item).starts_with(start);
        let found: Vec<ItemRc> = self.items(role).into_iter().filter(named).collect();
        let usable = found.iter().find(|item| is_enabled(item));
        usable
            .or(found.first())
            .unwrap_or_else(|| panic!("no {role:?} named {start}"))
            .clone()
    }
}

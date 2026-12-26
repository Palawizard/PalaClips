use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use palaclips_app_core::notice::Sight;
use palaclips_app_core::settings::{OnClose, Theme};
use palaclips_app_core::view::navigation::Move;
use palaclips_app_core::{AppCore, AppEvent};
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::Localized;
use slint::language::ColorScheme;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::{ElementState, MouseButton, WindowEvent};
use slint::winit_030::winit::window::{self, WindowAttributes};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, Global, PlatformError};

use crate::keyboard::Keyboard;
use crate::page::Page;
use crate::ui::{MainWindow, Motion, Palette, Shell};
use crate::worker::Worker;
use crate::{app, desktop, drag, icons, motion};

const TEST_WINDOW_ENV: &str = "PALACLIPS_TEST_WINDOW";
const LAST_WORK: Duration = Duration::from_secs(2);

static OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static WINDOW: RefCell<Option<Rc<Page>>> = const { RefCell::new(None) };
    static LAST_WORKER: RefCell<Option<Rc<Worker>>> = const { RefCell::new(None) };
}

#[cfg(not(test))]
pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

// Tests run side by side: each has its own window, known to the threads it started.
#[cfg(test)]
pub fn is_open() -> bool {
    crate::testing::main_thread::is_known()
}

#[cfg(test)]
pub fn forget_in_a_test() {
    WINDOW.set(None);
    LAST_WORKER.set(None);
}

fn current() -> Option<Rc<Page>> {
    WINDOW.with_borrow(Clone::clone)
}

fn test_position() -> Option<PhysicalPosition<i32>> {
    let value = std::env::var(TEST_WINDOW_ENV).ok()?;
    let (x, y) = value.split_once(',')?;
    Some(PhysicalPosition::new(
        x.trim().parse().ok()?,
        y.trim().parse().ok()?,
    ))
}

pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    let theme = app::core().map_or(Theme::System, |core| core.theme());
    let attributes = attributes.with_theme(Some(title_bar(shown_theme(theme))));
    match test_position() {
        Some(position) => attributes.with_position(position).with_active(false),
        None => attributes,
    }
}

// Read here for the whole window: once it was given a theme, winit does not follow the one of Windows any more.
// https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/event_loop.rs#L2426
fn shown_theme(theme: Theme) -> ColorScheme {
    match theme {
        Theme::System if desktop::apps_are_light() => ColorScheme::Light,
        Theme::System | Theme::Dark => ColorScheme::Dark,
        Theme::Light => ColorScheme::Light,
    }
}

fn title_bar(shown: ColorScheme) -> window::Theme {
    match shown {
        ColorScheme::Light => window::Theme::Light,
        _ => window::Theme::Dark,
    }
}

pub fn open(core: &Arc<AppCore>) -> Result<(), PlatformError> {
    if let Some(page) = current() {
        bring_to_front(page.ui().window());
        return Ok(());
    }
    let page = Page::new(core)?;
    let ui = page.ui();
    apply_theme(ui, core.theme());
    Motion::get(ui).set_allowed(motion::allowed());
    Shell::get(ui).set_window_icon(icons::window());
    watch(&page);
    listen(&page);
    if let Err(error) = page.ui().show() {
        close();
        return Err(error);
    }
    begin(&page);
    set_rate(page.core(), LevelRate::Focused);
    Ok(())
}

pub fn begin(page: &Page) {
    page.status().start();
    page.onboarding().start();
}

// The engine may have changed while the page was being made: nobody was there to receive it.
pub fn listen(page: &Rc<Page>) {
    WINDOW.set(Some(page.clone()));
    OPEN.store(true, Ordering::Relaxed);
    page.catch_up();
}

pub fn apply_theme(ui: &MainWindow, theme: Theme) {
    let shown = shown_theme(theme);
    Palette::get(ui).set_color_scheme(shown);
    ui.window()
        .with_winit_window(|window| window.set_theme(Some(title_bar(shown))));
}

// False when the window has a question to ask first.
pub fn leave(page: &Page) -> bool {
    if page.core().on_close() == OnClose::Quit {
        if let Some(question) = page.core().quit_question() {
            page.ask_to_quit(question);
            return false;
        }
        app::quit();
        return true;
    }
    page.core().tell_it_stays();
    app::on_main_thread(close);
    true
}

pub fn close() {
    OPEN.store(false, Ordering::Relaxed);
    if let Some(page) = WINDOW.take() {
        if let Err(error) = page.ui().hide() {
            tracing::warn!(%error, "window not hidden before it closes");
        }
        // The file of a clip on its way to the recycle bin must not be open any more.
        page.player().close_with_the_window();
        page.gallery().close();
        page.audio().close();
        page.settings().close();
        set_rate(page.core(), LevelRate::Off);
        page.core().window_closed();
        LAST_WORKER.set(Some(page.worker()));
    }
}

// For failures whose own place on screen is gone: the page says them, or notifications do.
pub fn tell(errors: Vec<Localized>) {
    match (page(), app::core()) {
        (Some(page), _) => page.fail_all(errors),
        (None, Some(core)) => {
            for error in errors {
                core.tell_without_a_window(&[], &error);
            }
        }
        (None, None) => {
            for error in errors {
                tracing::warn!(%error, "an error with nobody to tell it");
            }
        }
    }
}

pub fn receive(event: AppEvent) {
    let Some(page) = page() else {
        if let Some(core) = app::core() {
            core.work_moved(&event, Sight::Closed);
        }
        return;
    };
    page.core().work_moved(&event, sight(&page));
    page.receive(event);
}

pub fn sight(page: &Page) -> Sight {
    if is_minimized(page) {
        Sight::Minimized
    } else if is_in_front(page) {
        Sight::Front
    } else {
        Sight::Behind
    }
}

#[cfg(test)]
thread_local! {
    pub static MINIMIZED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub static BEHIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn is_minimized(_page: &Page) -> bool {
    MINIMIZED.get()
}

#[cfg(not(test))]
fn is_minimized(page: &Page) -> bool {
    minimized(page.ui().window())
}

#[cfg(test)]
fn is_in_front(_page: &Page) -> bool {
    !BEHIND.get()
}

// A failure must not wait behind a game: only a window that has the focus is sure to be looked at.
#[cfg(not(test))]
fn is_in_front(page: &Page) -> bool {
    page.ui()
        .window()
        .with_winit_window(|window| window.has_focus())
        .unwrap_or(true)
}

fn minimized(window: &slint::Window) -> bool {
    window
        .with_winit_window(|window| window.is_minimized())
        .flatten()
        .unwrap_or(false)
}

pub fn page() -> Option<Rc<Page>> {
    current()
}

// The app may stop right after the window, before the worker had time to end what it was given.
pub fn wait_for_last_work() {
    if let Some(worker) = LAST_WORKER.take()
        && !worker.wait(LAST_WORK)
    {
        tracing::warn!("window work still running when the app ended");
    }
}

pub fn with_page(action: impl FnOnce(&Rc<Page>)) {
    if let Some(page) = current() {
        action(&page);
    }
}

pub fn theme_of_windows_changed() {
    if let Some(page) = current() {
        Shell::get(page.ui()).set_window_icon(icons::window());
        apply_theme(page.ui(), page.core().theme());
    }
}

fn bring_to_front(window: &slint::Window) {
    window.with_winit_window(|window| {
        window.set_visible(true);
        window.set_minimized(false);
        window.focus_window();
    });
}

fn set_rate(core: &AppCore, rate: LevelRate) {
    core.set_level_rate(rate);
    core.apply_performance(rate != LevelRate::Off);
}

// Only comes while the pointer is over the window, unlike a shortcut.
fn side_button(event: &WindowEvent) -> Option<Move> {
    let WindowEvent::MouseInput {
        state: ElementState::Pressed,
        button,
        ..
    } = event
    else {
        return None;
    };
    match button {
        MouseButton::Back => Some(Move::Back),
        MouseButton::Forward => Some(Move::Forward),
        _ => None,
    }
}

fn rate_after(event: &WindowEvent, minimized: impl Fn() -> bool) -> Option<LevelRate> {
    match event {
        WindowEvent::Focused(true) => Some(LevelRate::Focused),
        WindowEvent::Focused(false) if !minimized() => Some(LevelRate::Background),
        WindowEvent::Resized(_) if minimized() => Some(LevelRate::Off),
        _ => None,
    }
}

pub fn close_requested(page: &Weak<Page>) -> CloseRequestResponse {
    let goes = page
        .upgrade()
        .is_none_or(|page| page.may_close() && leave(&page));
    if goes {
        CloseRequestResponse::HideWindow
    } else {
        CloseRequestResponse::KeepWindowShown
    }
}

fn watch(page: &Rc<Page>) {
    let window = page.ui().window();
    let asked: Weak<Page> = Rc::downgrade(page);
    window.on_close_requested(move || close_requested(&asked));
    let watched = Rc::downgrade(page);
    let mut keyboard = Keyboard::default();
    window.on_winit_window_event(move |window, event| {
        if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
            app::on_main_thread(|| with_page(|page| page.player().rescale()));
        }
        follow_files(event);
        if let Some(step) = side_button(event) {
            app::on_main_thread(move || with_page(|page| page.retrace(step)));
            return EventResult::PreventDefault;
        }
        let press = keyboard.read(event);
        if let (Some(press), Some(page)) = (press, watched.upgrade())
            && page.settings().hotkeys().takes(&press)
        {
            return EventResult::PreventDefault;
        }
        let Some(rate) = rate_after(event, || minimized(window)) else {
            return EventResult::Propagate;
        };
        if let Some(page) = watched.upgrade() {
            if rate == LevelRate::Focused {
                Motion::get(page.ui()).set_allowed(motion::allowed());
            }
            follow_rate(&page, rate);
        }
        EventResult::Propagate
    });
}

// Windows says each file on its own, when it comes over the window then when it is dropped.
fn follow_files(event: &WindowEvent) {
    // A clip of the gallery that passes over its own window.
    if drag::under_way() {
        return;
    }
    match event {
        WindowEvent::HoveredFile(_) => {
            app::on_main_thread(|| with_page(|page| page.compress().files_over(true)));
        }
        WindowEvent::HoveredFileCancelled => {
            app::on_main_thread(|| with_page(|page| page.compress().files_over(false)));
        }
        WindowEvent::DroppedFile(path) => {
            let path = path.clone();
            app::on_main_thread(move || with_page(|page| page.compress().dropped(&path)));
        }
        _ => {}
    }
}

pub fn follow_rate(page: &Page, rate: LevelRate) {
    page.meters().set_focused(rate == LevelRate::Focused);
    page.set_rate(rate);
    set_rate(page.core(), rate);
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::TestApp;
    use slint::Model;
    use slint::winit_030::winit::dpi::PhysicalSize;
    use slint::winit_030::winit::event::DeviceId;

    use super::*;
    use crate::testing::Opened;
    use crate::ui::{Compress, Place};

    #[test]
    fn a_clip_dragged_over_its_own_window_is_not_dropped_on_it() {
        let app = TestApp::with_engine("window-own-drag");
        let video = app.video_clip("ace");
        let opened = Opened::at(&app, Place::Compress);
        listen(&opened.page);
        let shown = Compress::get(opened.page.ui());
        for (its_own, taken) in [(true, 0), (false, 1)] {
            drag::UNDER_WAY.set(its_own);
            follow_files(&WindowEvent::HoveredFile(video.clone()));
            opened.work_done();
            assert_eq!(shown.get_dropping(), !its_own);
            follow_files(&WindowEvent::DroppedFile(video.clone()));
            opened.work_done();
            assert_eq!(shown.get_drafts().row_count(), taken);
        }
    }

    #[test]
    fn the_side_buttons_of_the_mouse_move_when_they_are_pressed() {
        let event = |state, button| WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button,
        };
        let (down, up) = (ElementState::Pressed, ElementState::Released);
        for (event, expected) in [
            (event(down, MouseButton::Back), Some(Move::Back)),
            (event(down, MouseButton::Forward), Some(Move::Forward)),
            (event(up, MouseButton::Back), None),
            (event(down, MouseButton::Left), None),
            (event(down, MouseButton::Middle), None),
        ] {
            assert_eq!(side_button(&event), expected, "{event:?}");
        }
    }

    #[test]
    fn the_levels_slow_down_without_the_focus_and_stop_once_minimized() {
        let (gained, lost) = (WindowEvent::Focused(true), WindowEvent::Focused(false));
        let resized = WindowEvent::Resized(PhysicalSize::new(0, 0));
        for (event, minimized, expected) in [
            (&gained, false, Some(LevelRate::Focused)),
            (&lost, false, Some(LevelRate::Background)),
            (&lost, true, None),
            (&resized, true, Some(LevelRate::Off)),
            (&resized, false, None),
            (&WindowEvent::Destroyed, true, None),
        ] {
            let rate = rate_after(event, || minimized);
            assert_eq!(rate, expected, "{event:?} {minimized}");
        }
    }

    #[test]
    fn the_window_takes_the_chosen_theme_or_the_one_of_windows() {
        let (dark, light) = (window::Theme::Dark, window::Theme::Light);
        for (theme, light_apps, expected) in [
            (Theme::System, false, dark),
            (Theme::System, true, light),
            (Theme::Dark, true, dark),
            (Theme::Light, false, light),
        ] {
            desktop::LIGHT_APPS.set(light_apps);
            assert_eq!(title_bar(shown_theme(theme)), expected, "{theme:?}");
        }
    }
}

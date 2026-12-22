use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use palaclips_app_core::settings::Theme;
use palaclips_app_core::{AppCore, AppEvent};
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::Localized;
use slint::language::ColorScheme;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::window::{self, WindowAttributes};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, Global, PlatformError};

use crate::page::Page;
use crate::ui::{MainWindow, Motion, Palette, Shell};
use crate::worker::Worker;
use crate::{app, icons, motion};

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
    let attributes = attributes.with_theme(title_bar(theme));
    match test_position() {
        Some(position) => attributes.with_position(position).with_active(false),
        None => attributes,
    }
}

fn title_bar(theme: Theme) -> Option<window::Theme> {
    match theme {
        Theme::System => None,
        Theme::Dark => Some(window::Theme::Dark),
        Theme::Light => Some(window::Theme::Light),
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
    page.status().start();
    set_rate(page.core(), LevelRate::Focused);
    Ok(())
}

// The engine may have changed while the page was being made: nobody was there to receive it.
pub fn listen(page: &Rc<Page>) {
    WINDOW.set(Some(page.clone()));
    OPEN.store(true, Ordering::Relaxed);
    page.engine_state(page.core().state());
}

// Setting the property at all would cut its link with the theme of Windows.
pub fn apply_theme(ui: &MainWindow, theme: Theme) {
    match theme {
        Theme::System => {}
        Theme::Dark => Palette::get(ui).set_color_scheme(ColorScheme::Dark),
        Theme::Light => Palette::get(ui).set_color_scheme(ColorScheme::Light),
    }
}

pub fn close() {
    OPEN.store(false, Ordering::Relaxed);
    if let Some(page) = WINDOW.take() {
        if let Err(error) = page.ui().hide() {
            tracing::warn!(%error, "fenêtre non masquée avant sa fermeture");
        }
        // The file of a clip on its way to the recycle bin must not be open any more.
        page.player().close_with_the_window();
        page.gallery().close();
        page.audio().close();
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
                tracing::warn!(%error, "erreur sans personne pour la dire");
            }
        }
    }
}

// An export may end after the window: its trouble is the only news that still has to be told.
pub fn receive(event: AppEvent) {
    match (page(), event) {
        (Some(page), event) => page.receive(event),
        (None, AppEvent::ExportFinished(finished)) => tell(finished.trouble()),
        (None, _) => {}
    }
}

pub fn page() -> Option<Rc<Page>> {
    current()
}

// The app may stop right after the window, before the worker had time to end what it was given.
pub fn wait_for_last_work() {
    if let Some(worker) = LAST_WORKER.take()
        && !worker.wait(LAST_WORK)
    {
        tracing::warn!("travail de la fenêtre encore en cours à la sortie");
    }
}

pub fn with_page(action: impl FnOnce(&Rc<Page>)) {
    if let Some(page) = current() {
        action(&page);
    }
}

pub fn refresh_icon() {
    if let Some(page) = current() {
        Shell::get(page.ui()).set_window_icon(icons::window());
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

fn rate_after(event: &WindowEvent, minimized: impl Fn() -> bool) -> Option<LevelRate> {
    match event {
        WindowEvent::Focused(true) => Some(LevelRate::Focused),
        WindowEvent::Focused(false) if !minimized() => Some(LevelRate::Background),
        WindowEvent::Resized(_) if minimized() => Some(LevelRate::Off),
        _ => None,
    }
}

fn watch(page: &Rc<Page>) {
    let window = page.ui().window();
    let asked: Weak<Page> = Rc::downgrade(page);
    window.on_close_requested(move || {
        if asked.upgrade().is_some_and(|page| !page.may_close()) {
            return CloseRequestResponse::KeepWindowShown;
        }
        app::on_main_thread(close);
        CloseRequestResponse::HideWindow
    });
    let watched = Rc::downgrade(page);
    window.on_winit_window_event(move |window, event| {
        let minimized = || {
            window
                .with_winit_window(|window| window.is_minimized())
                .flatten()
                .unwrap_or(false)
        };
        if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
            app::on_main_thread(|| with_page(|page| page.player().rescale()));
        }
        let Some(rate) = rate_after(event, minimized) else {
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

pub fn follow_rate(page: &Page, rate: LevelRate) {
    page.meters().set_focused(rate == LevelRate::Focused);
    page.capture().set_focused(rate == LevelRate::Focused);
    page.audio().set_rate(rate);
    set_rate(page.core(), rate);
}

#[cfg(test)]
mod tests {
    use slint::winit_030::winit::dpi::PhysicalSize;

    use super::*;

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
    fn the_title_bar_takes_the_chosen_theme_or_the_one_of_windows() {
        for (theme, expected) in [
            (Theme::System, None),
            (Theme::Dark, Some(window::Theme::Dark)),
            (Theme::Light, Some(window::Theme::Light)),
        ] {
            assert_eq!(title_bar(theme), expected);
        }
    }
}

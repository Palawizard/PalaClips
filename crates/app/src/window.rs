use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_app_core::settings::Theme;
use palaclips_app_core::{AppCore, AppEvent};
use palaclips_engine::engine::LevelRate;
use slint::language::ColorScheme;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::window::{self, WindowAttributes};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, Global, PlatformError};

use crate::page::Page;
use crate::ui::{MainWindow, Motion, Palette, Shell};
use crate::{app, icons, motion};

const TEST_WINDOW_ENV: &str = "PALACLIPS_TEST_WINDOW";

static OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static WINDOW: RefCell<Option<Rc<Page>>> = const { RefCell::new(None) };
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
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
    WINDOW.set(Some(page.clone()));
    OPEN.store(true, Ordering::Relaxed);
    if let Err(error) = page.ui().show() {
        close();
        return Err(error);
    }
    page.status().start();
    set_rate(page.core(), LevelRate::Focused);
    Ok(())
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
        set_rate(page.core(), LevelRate::Off);
        page.core().window_closed();
    }
}

pub fn receive(event: AppEvent) {
    if let Some(page) = current() {
        page.receive(event);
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
        let rate = match event {
            WindowEvent::Focused(true) => LevelRate::Focused,
            WindowEvent::Focused(false) if !minimized() => LevelRate::Background,
            WindowEvent::Resized(_) if minimized() => LevelRate::Off,
            _ => return EventResult::Propagate,
        };
        if let Some(page) = watched.upgrade() {
            if rate == LevelRate::Focused {
                Motion::get(page.ui()).set_allowed(motion::allowed());
            }
            page.status().set_focused(rate == LevelRate::Focused);
            set_rate(page.core(), rate);
        }
        EventResult::Propagate
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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

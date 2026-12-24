use std::sync::Arc;

use palaclips_app_core::tray::{TrayAction, TrayEntry, TrayLook, TrayView};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{app, icons};

pub struct Tray(TrayIcon);

impl Tray {
    pub fn new(view: &TrayView) -> Result<Self, String> {
        let tray = TrayIconBuilder::new()
            .with_tooltip(&view.tooltip)
            .with_menu(Box::new(menu(&view.entries)?))
            .with_menu_on_left_click(false)
            .with_icon(icon(view.look)?)
            .build()
            .map_err(|error| error.to_string())?;
        MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
            if let Some(action) = TrayAction::from_id(event.id().as_ref()) {
                app::on_main_thread(move || app::run_tray(action));
            }
        })));
        TrayIconEvent::set_event_handler(Some(|event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                app::on_main_thread(app::open_window);
            }
        }));
        Ok(Self(tray))
    }

    pub fn refresh(&self, view: &TrayView) {
        self.refresh_icon(view.look);
        if let Err(error) = self.0.set_tooltip(Some(&view.tooltip)) {
            tracing::warn!(%error, "infobulle de la zone de notification non changée");
        }
        match menu(&view.entries) {
            Ok(menu) => self.0.set_menu(Some(Box::new(menu))),
            Err(error) => {
                tracing::warn!(%error, "menu de la zone de notification non changé");
            }
        }
    }

    pub fn refresh_icon(&self, look: TrayLook) {
        let changed = icon(look).and_then(|icon| {
            self.0
                .set_icon(Some(icon))
                .map_err(|error| error.to_string())
        });
        if let Err(error) = changed {
            tracing::warn!(%error, "icône de la zone de notification non changée");
        }
    }
}

fn menu(entries: &[TrayEntry]) -> Result<Menu, String> {
    let menu = Menu::new();
    for entry in entries {
        match entry {
            TrayEntry::Item {
                action,
                label,
                enabled,
            } => menu.append(&MenuItem::with_id(action.id(), label, *enabled, None)),
            TrayEntry::Separator => menu.append(&PredefinedMenuItem::separator()),
        }
        .map_err(|error| error.to_string())?;
    }
    Ok(menu)
}

fn icon(look: TrayLook) -> Result<Icon, String> {
    let pixels = icons::tray(look).ok_or("image illisible")?;
    Icon::from_rgba(pixels.as_bytes().to_vec(), pixels.width(), pixels.height())
        .map_err(|error| error.to_string())
}

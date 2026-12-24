use std::sync::Arc;

use palaclips_app_core::TrayState;
use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::tray::{self, TrayAction};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{app, icons};

pub struct Tray(TrayIcon);

impl Tray {
    pub fn new(language: Language, state: TrayState) -> Result<Self, String> {
        let tray = TrayIconBuilder::new()
            .with_tooltip(i18n::text(language, "app.name"))
            .with_menu(Box::new(menu(language, state)?))
            .with_menu_on_left_click(false)
            .with_icon(icon(state.recording)?)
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

    pub fn refresh_menu(&self, language: Language, state: TrayState) {
        match menu(language, state) {
            Ok(menu) => self.0.set_menu(Some(Box::new(menu))),
            Err(error) => {
                tracing::warn!(%error, "menu de la zone de notification non changé");
            }
        }
    }

    pub fn refresh_icon(&self, recording: bool) {
        let changed = icon(recording).and_then(|icon| {
            self.0
                .set_icon(Some(icon))
                .map_err(|error| error.to_string())
        });
        if let Err(error) = changed {
            tracing::warn!(%error, "icône de la zone de notification non changée");
        }
    }
}

fn menu(language: Language, state: TrayState) -> Result<Menu, String> {
    let menu = Menu::new();
    for (action, label) in tray::menu(language, state) {
        menu.append(&MenuItem::with_id(action.id(), label, true, None))
            .map_err(|error| error.to_string())?;
    }
    Ok(menu)
}

fn icon(recording: bool) -> Result<Icon, String> {
    let pixels = icons::tray(recording).ok_or("image illisible")?;
    Icon::from_rgba(pixels.as_bytes().to_vec(), pixels.width(), pixels.height())
        .map_err(|error| error.to_string())
}

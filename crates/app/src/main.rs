#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod app_browser;
mod app_icons;
mod audio;
mod autostart;
mod capture;
mod compress;
mod desktop;
mod dialogs;
mod discord;
mod draft;
mod drag;
mod encoder_probe;
mod estimates;
mod fonts;
mod gallery;
mod icons;
mod instance;
mod keyboard;
mod keys;
mod menus;
mod meters;
mod motion;
mod onboarding;
mod page;
mod pictures;
mod player;
mod program;
mod rows;
mod settings;
mod shell;
mod shortcuts;
mod status;
#[cfg(test)]
mod testing;
mod texts;
mod tiles;
mod tray;
mod ui;
mod updates;
mod window;
mod wiring;
mod worker;

use std::process::ExitCode;
use std::time::Duration;

use palaclips_app_core::compress::forget_copies;
use palaclips_app_core::i18n::{self, system_language};
use palaclips_app_core::logging;
use palaclips_engine::events::Localized;
use palaclips_engine::{migrate, paths};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
use windows::core::HSTRING;

use crate::instance::{Claim, Handlers, Instance};

const FIRST_INSTANCE_PATIENCE: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some(encoder_probe::ARG.as_ref()) {
        return if encoder_probe::child().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let handlers = Handlers {
        opened_again: || app::on_main_thread(app::open_window),
        session_ended: app::end_session,
    };
    let claim = match instance::claim(shell::APP_ID, handlers, FIRST_INSTANCE_PATIENCE) {
        Ok(Claim::HandedOver) => return ExitCode::SUCCESS,
        Ok(Claim::Unanswered) => {
            show_failure(&Localized::new("app_not_answering"));
            return ExitCode::FAILURE;
        }
        Ok(Claim::First(instance)) => Ok(instance),
        Err(error) => Err(error),
    };
    let log_problem = logging::init().err();
    tracing::info!(version = program::VERSION, "PalaClips starts");
    if let Some(error) = claim.as_ref().map_or_else(Some, Instance::unreachable) {
        tracing::warn!(%error, "a second start will not open the window of this one");
    }
    if instance::is_alone(&claim) {
        // Before the window: a copy made meanwhile would go with the old ones.
        forget_copies();
        std::thread::spawn(remove_web_data);
    } else if claim.is_ok() {
        tracing::warn!("another PalaClips is open and does not receive messages");
    }
    match app::run(log_problem) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "PalaClips could not start");
            show_failure(&error.localized());
            ExitCode::FAILURE
        }
    }
}

fn remove_web_data() {
    match paths::local_dir() {
        Ok(local) => {
            for (dir, error) in migrate::remove_web_data(&local) {
                tracing::warn!(%error, dir = %dir.display(), "data of the old interface kept");
            }
        }
        Err(error) => tracing::warn!(%error, "local folder not found"),
    }
}

fn show_failure(failure: &Localized) {
    let language = system_language();
    let text = HSTRING::from(i18n::render(language, failure));
    let title = HSTRING::from(i18n::text(language, "app.name"));
    // SAFETY: both strings end with a zero and live until the box is closed.
    unsafe { MessageBoxW(None, &text, &title, MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}

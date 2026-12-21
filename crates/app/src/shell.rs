use std::path::{Path, PathBuf};

use palaclips_app_core::hotkeys::Shortcut;
use palaclips_app_core::i18n::Language;
use palaclips_app_core::{AppEvent, Shell, TrayState};
use palaclips_engine::chime::{self, Sound};
use palaclips_engine::library::{copy_files_to_clipboard, move_to_recycle_bin};
use tauri_winrt_notification::Toast;

use crate::{app, autostart, shortcuts, window};

pub const APP_ID: &str = "com.palawi.palaclips";

#[derive(Debug)]
pub struct NativeShell;

impl Shell for NativeShell {
    fn emit(&self, event: &AppEvent) {
        if !window::is_open() && !matches!(event, AppEvent::ExportFinished(_)) {
            return;
        }
        let event = event.clone();
        // The window may close between the event and its turn in the main thread.
        app::on_main_thread(move || match (window::page(), event) {
            (Some(page), event) => page.receive(event),
            (None, AppEvent::ExportFinished(finished)) => {
                if let Some(core) = app::core() {
                    for error in finished.trouble() {
                        core.tell_without_a_window(&[], &error);
                    }
                }
            }
            (None, _) => {}
        });
    }

    fn toast(&self, title: &str, body: &str) {
        let toast = Toast::new(app_id()).title(title).text1(body).sound(None);
        if let Err(error) = toast.show() {
            tracing::warn!(%error, "notification non affichée");
        }
    }

    fn play(&self, sound: Sound) {
        chime::play(sound);
    }

    fn refresh_tray_menu(&self, language: Language, state: TrayState) {
        app::on_main_thread(move || app::with_tray(|tray| tray.refresh_menu(language, state)));
    }

    fn refresh_tray_icon(&self, recording: bool) {
        app::on_main_thread(move || app::with_tray(|tray| tray.refresh_icon(recording)));
    }

    fn register_hotkey(&self, shortcut: &Shortcut) -> Result<(), String> {
        shortcuts::register(shortcut)
    }

    fn unregister_hotkey(&self, shortcut: &Shortcut) {
        shortcuts::unregister(shortcut);
    }

    fn autostart(&self) -> Result<bool, String> {
        autostart::enabled().map_err(|error| error.message())
    }

    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        autostart::set(enabled).map_err(|error| error.message())
    }

    fn recycle(&self, path: &Path) -> palaclips_engine::Result<()> {
        move_to_recycle_bin(path)
    }

    fn copy_files(&self, paths: &[PathBuf]) -> palaclips_engine::Result<()> {
        copy_files_to_clipboard(paths)
    }
}

// Windows drops the notifications of an identifier that no installer registered.
fn app_id() -> &'static str {
    let built_here = std::env::current_exe().is_ok_and(|exe| {
        exe.parent()
            .is_some_and(|dir| dir.ends_with("target/debug") || dir.ends_with("target/release"))
    });
    if built_here {
        Toast::POWERSHELL_APP_ID
    } else {
        APP_ID
    }
}

use std::path::{Path, PathBuf};

use palaclips_app_core::hotkeys::Shortcut;
use palaclips_app_core::i18n::Language;
use palaclips_app_core::notice::Notice;
use palaclips_app_core::{AppEvent, Shell, TrayState};
use palaclips_engine::chime::{self, Sound};
use palaclips_engine::library::{copy_files_to_clipboard, move_to_recycle_bin};
use tauri_winrt_notification::Toast;

use crate::{app, autostart, shortcuts, window};

pub use palaclips_engine::paths::APP_ID;

// What is told even when no window is left to show it.
fn is_owed(event: &AppEvent) -> bool {
    match event {
        AppEvent::ExportFinished(_) => true,
        AppEvent::CompressChanged(job) => job.is_finished(),
        _ => false,
    }
}

#[derive(Debug)]
pub struct NativeShell;

impl Shell for NativeShell {
    fn emit(&self, event: &AppEvent) {
        if is_owed(event) {
            let event = event.clone();
            return app::before_leaving(move || window::receive(event));
        }
        if !window::is_open() {
            return;
        }
        let event = event.clone();
        // The window may close between the event and its turn in the main thread.
        app::on_main_thread(move || window::receive(event));
    }

    fn toast(&self, notice: &Notice) {
        let answered = notice.clone();
        let mut toast = Toast::new(app_id())
            .title(&notice.title)
            .text1(&notice.body)
            .sound(None)
            .on_activated(move |button| {
                let notice = answered.clone();
                app::on_main_thread(move || app::answer(&notice, button.is_some()));
                Ok(())
            });
        if let Some(copy) = &notice.copy {
            toast = toast.add_button(&copy.label, "copy");
        }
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

#[cfg(test)]
mod tests {
    use palaclips_app_core::compress::JobState;
    use palaclips_app_core::testing::TestApp;
    use palaclips_engine::events::Localized;

    use super::*;

    #[test]
    fn only_the_end_of_a_compression_is_told_without_a_window() {
        let app = TestApp::new("shell-owed");
        let owed = |state| is_owed(&AppEvent::CompressChanged(app.held_job("ace.mp4", state)));
        assert!(!owed(JobState::Queued));
        assert!(owed(JobState::Cancelled), "it may end the queue");
        let error = Localized::new("file_missing");
        assert!(owed(JobState::Failed { error }));
    }
}

use std::path::{Path, PathBuf};

use palaclips_app_core::hotkeys::Shortcut;
use palaclips_app_core::notice::Notice;
use palaclips_app_core::tray::TrayView;
use palaclips_app_core::{AppEvent, Shell};
use palaclips_engine::chime::{self, Sound};
use palaclips_engine::library::{copy_files_to_clipboard, move_to_recycle_bin, recycle_or_refuse};
use tauri_winrt_notification::Toast;
use windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};
use windows::core::HSTRING;

use crate::{app, autostart, shortcuts, window};

pub use palaclips_engine::paths::APP_ID;

#[derive(Debug)]
pub struct NativeShell;

impl Shell for NativeShell {
    fn emit(&self, event: &AppEvent) {
        if event.ends_a_work() {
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

    fn toast(&self, notice: &Notice) -> bool {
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
        let shown = toast.show();
        if let Err(error) = &shown {
            tracing::warn!(%error, "notification non affichée");
        }
        shown.is_ok() && notices_are_on()
    }

    fn play(&self, sound: Sound) {
        chime::play(sound);
    }

    fn refresh_tray(&self, view: &TrayView) {
        let view = view.clone();
        app::on_main_thread(move || app::with_tray(|tray| tray.refresh(&view)));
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

    fn recycle_or_refuse(&self, path: &Path) -> palaclips_engine::Result<()> {
        recycle_or_refuse(path)
    }

    fn copy_files(&self, paths: &[PathBuf]) -> palaclips_engine::Result<()> {
        copy_files_to_clipboard(paths)
    }
}

// Windows takes a notification without an error even when someone turned off those of the app.
fn notices_are_on() -> bool {
    let setting = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id()))
        .and_then(|notifier| notifier.Setting());
    let off = matches!(&setting, Ok(setting) if *setting != NotificationSetting::Enabled);
    if off {
        tracing::warn!(?setting, "notifications are turned off in Windows");
    }
    !off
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
    use palaclips_app_core::testing::Scratch;
    use palaclips_engine::EngineError;

    use super::*;

    // Windows has no recycle bin for a file reached through the network.
    #[test]
    fn a_file_without_a_recycle_bin_is_refused_and_left_whole() {
        let folder = Scratch::new("shell-no-bin");
        std::fs::create_dir_all(&*folder).expect("folder");
        let file = folder.join("clip.mp4");
        std::fs::write(&file, b"clip").expect("file");
        let local = file.to_string_lossy().replacen(':', "$", 1);
        let far = PathBuf::from(format!(r"\\localhost\{local}"));
        assert!(
            far.exists(),
            "this test needs the C$ share and an administrator account"
        );
        let refused = NativeShell.recycle_or_refuse(&far);
        assert!(
            matches!(refused, Err(EngineError::NoRecycleBin)),
            "{refused:?}"
        );
        assert_eq!(std::fs::read(&file).expect("kept"), b"clip");
    }
}

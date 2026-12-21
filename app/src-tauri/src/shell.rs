use std::path::{Path, PathBuf};

use palaclips_app_core::hotkeys::Shortcut;
use palaclips_app_core::i18n::Language;
use palaclips_app_core::{AppEvent, Shell, TrayState};
use palaclips_engine::chime::{self, Sound};
use palaclips_engine::library::{copy_files_to_clipboard, move_to_recycle_bin};
use serde::Serialize;
use tauri::Emitter;
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;

use crate::{shortcuts, tray};

#[derive(Debug)]
pub struct TauriShell(pub tauri::AppHandle);

impl TauriShell {
    fn send(&self, name: &str, payload: impl Serialize + Clone) {
        if let Err(error) = self.0.emit(name, payload) {
            tracing::warn!(%error, name, "événement non transmis à l'interface");
        }
    }
}

fn event_name(event: &AppEvent) -> &'static str {
    match event {
        AppEvent::Engine(_) => "engine-event",
        AppEvent::ConfigChanged(_) => "config-changed",
        AppEvent::HotkeysChanged => "hotkeys-changed",
        AppEvent::LibraryChanged(_) => "library-changed",
        AppEvent::CompressChanged(_) => "compress-changed",
        AppEvent::ExportProgress(_) => "export-progress",
        AppEvent::ExportFinished(_) => "export-finished",
    }
}

impl Shell for TauriShell {
    fn emit(&self, event: &AppEvent) {
        let name = event_name(event);
        match event {
            AppEvent::Engine(event) => self.send(name, event),
            AppEvent::ConfigChanged(config) => self.send(name, config),
            AppEvent::HotkeysChanged => self.send(name, ()),
            AppEvent::LibraryChanged(change) => self.send(name, change),
            AppEvent::CompressChanged(job) => self.send(name, job),
            AppEvent::ExportProgress(progress) => self.send(name, progress),
            AppEvent::ExportFinished(finished) => self.send(name, finished),
        }
    }

    fn toast(&self, title: &str, body: &str) {
        let toast = self.0.notification().builder().title(title).body(body);
        if let Err(error) = toast.show() {
            tracing::warn!(%error, "notification non affichée");
        }
    }

    fn play(&self, sound: Sound) {
        chime::play(sound);
    }

    fn refresh_tray_menu(&self, language: Language, state: TrayState) {
        tray::refresh_menu(&self.0, language, state);
    }

    fn refresh_tray_icon(&self, recording: bool) {
        tray::refresh_icon(&self.0, recording);
    }

    fn register_hotkey(&self, shortcut: &Shortcut) -> Result<(), String> {
        shortcuts::register(&self.0, shortcut).map_err(|error| error.to_string())
    }

    fn unregister_hotkey(&self, shortcut: &Shortcut) {
        shortcuts::unregister(&self.0, shortcut);
    }

    fn autostart(&self) -> Result<bool, String> {
        self.0
            .autolaunch()
            .is_enabled()
            .map_err(|error| error.to_string())
    }

    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        let autolaunch = self.0.autolaunch();
        if enabled {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        }
        .map_err(|error| error.to_string())
    }

    fn recycle(&self, path: &Path) -> palaclips_engine::Result<()> {
        move_to_recycle_bin(path)
    }

    fn copy_files(&self, paths: &[PathBuf]) -> palaclips_engine::Result<()> {
        copy_files_to_clipboard(paths)
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::compress::{CompressJob, JobState};
    use palaclips_app_core::export::{ExportFinished, ExportProgress};
    use palaclips_app_core::hotkeys::Hotkeys;
    use palaclips_app_core::library::LibraryChange;
    use palaclips_engine::events::{EngineEvent, EngineState};
    use palaclips_engine::library::{CompressCodec, CompressPlan};

    use super::*;
    use crate::commands::{HotkeysView, OnboardingChecks};

    fn fields_in_the_interface(name: &str) -> Vec<&'static str> {
        let contract = include_str!("../../src/lib/ipc.ts");
        let (_, after) = contract
            .split_once(&format!("export interface {name} {{"))
            .expect("interface");
        let (body, _) = after.split_once('}').expect("end");
        let mut fields: Vec<&str> = body
            .lines()
            .filter_map(|line| line.trim().split_once(':'))
            .map(|(field, _)| field)
            .collect();
        fields.sort_unstable();
        fields
    }

    #[test]
    fn the_interface_reads_the_fields_that_are_sent() {
        let hotkeys = HotkeysView {
            hotkeys: Hotkeys::default(),
            unavailable: Vec::new(),
            kept_from_games: Vec::new(),
        };
        let checks = OnboardingChecks {
            windows_build: None,
            windows_supported: true,
            webview: None,
            clips_dir_problem: None,
        };
        for (name, sent) in [
            ("HotkeysView", serde_json::to_value(hotkeys)),
            ("OnboardingChecks", serde_json::to_value(checks)),
        ] {
            let sent = sent.expect("json");
            let mut fields: Vec<&String> = sent.as_object().expect("object").keys().collect();
            fields.sort_unstable();
            assert_eq!(fields, fields_in_the_interface(name));
        }
    }

    #[test]
    fn the_interface_listens_to_every_event_by_its_name() {
        let listened = include_str!("../../src/lib/ipc.ts");
        for (event, expected) in [
            (
                AppEvent::Engine(EngineEvent::StateChanged {
                    state: EngineState::Idle,
                }),
                "engine-event",
            ),
            (AppEvent::ConfigChanged(Box::default()), "config-changed"),
            (AppEvent::HotkeysChanged, "hotkeys-changed"),
            (
                AppEvent::LibraryChanged(LibraryChange {
                    removed: Vec::new(),
                }),
                "library-changed",
            ),
            (
                AppEvent::CompressChanged(CompressJob {
                    id: 1,
                    source: String::new(),
                    target_bytes: 0,
                    codec: CompressCodec::H264,
                    plan: CompressPlan {
                        width: 0,
                        height: 0,
                        fps: 0,
                        video_kbps: 0,
                        audio_kbps: 0,
                        audio_tracks: 0,
                        copy_bytes: None,
                    },
                    state: JobState::Queued,
                }),
                "compress-changed",
            ),
            (
                AppEvent::ExportProgress(ExportProgress {
                    id: 1,
                    progress: 0.5,
                }),
                "export-progress",
            ),
            (
                AppEvent::ExportFinished(ExportFinished {
                    id: 1,
                    source: String::new(),
                    path: None,
                    error: None,
                    warnings: Vec::new(),
                }),
                "export-finished",
            ),
        ] {
            assert_eq!(event_name(&event), expected);
            assert!(listened.contains(&format!("\"{expected}\"")), "{expected}");
        }
    }
}

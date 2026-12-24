use std::path::{Path, PathBuf};

use palaclips_engine::EngineConfig;
use palaclips_engine::chime::Sound;
use palaclips_engine::events::EngineEvent;

use crate::compress::CompressJob;
use crate::export::{ExportFinished, ExportProgress};
use crate::hotkeys::Shortcut;
use crate::i18n::Language;
use crate::library::LibraryChange;
use crate::notice::Notice;

#[derive(Debug, Clone)]
pub enum AppEvent {
    Engine(EngineEvent),
    ConfigChanged(Box<EngineConfig>),
    HotkeysChanged,
    LibraryChanged(LibraryChange),
    CompressChanged(CompressJob),
    ExportProgress(ExportProgress),
    ExportFinished(ExportFinished),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrayState {
    pub recording: bool,
    pub clip_in_progress: bool,
}

pub trait Shell: std::fmt::Debug + Send + Sync + 'static {
    fn emit(&self, event: &AppEvent);
    fn toast(&self, notice: &Notice);
    fn play(&self, sound: Sound);
    fn refresh_tray_menu(&self, language: Language, state: TrayState);
    fn refresh_tray_icon(&self, recording: bool);
    fn register_hotkey(&self, shortcut: &Shortcut) -> Result<(), String>;
    fn unregister_hotkey(&self, shortcut: &Shortcut);
    fn autostart(&self) -> Result<bool, String>;
    fn set_autostart(&self, enabled: bool) -> Result<(), String>;
    fn recycle(&self, path: &Path) -> palaclips_engine::Result<()>;
    fn copy_files(&self, paths: &[PathBuf]) -> palaclips_engine::Result<()>;
}

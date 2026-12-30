use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use palaclips_engine::EngineConfig;
use palaclips_engine::EngineError;
use palaclips_engine::chime::Sound;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::encode::AdapterInfo;
use palaclips_engine::events::EngineEvent;
use palaclips_engine::foreground::{ForegroundWatch, ForegroundWindow};

use crate::compress::CompressJob;
use crate::export::{ExportFinished, ExportProgress};
use crate::hotkeys::Shortcut;
use crate::joining::{JoinFinished, JoinProgress};
use crate::library::LibraryChange;
use crate::notice::Notice;
use crate::tray::TrayView;

#[derive(Debug, Clone)]
pub enum AppEvent {
    Engine(EngineEvent),
    ConfigChanged(Box<EngineConfig>),
    HotkeysChanged,
    LibraryChanged(LibraryChange),
    CompressChanged(CompressJob),
    ExportProgress(ExportProgress),
    // The path of a clip that has to be closed: its extract is about to take its place.
    ExportReplaces(String),
    ExportFinished(ExportFinished),
    JoinProgress(JoinProgress),
    JoinFinished(JoinFinished),
}

// Stops when it is dropped.
pub trait WindowWatch: std::fmt::Debug + Send {}

impl WindowWatch for ForegroundWatch {}

pub trait Shell: std::fmt::Debug + Send + Sync + 'static {
    fn emit(&self, event: &AppEvent);
    // False when Windows refused to show it.
    fn toast(&self, notice: &Notice) -> bool;
    fn play(&self, sound: Sound);
    fn refresh_tray(&self, view: &TrayView);
    fn register_hotkey(&self, shortcut: &Shortcut) -> Result<(), String>;
    fn unregister_hotkey(&self, shortcut: &Shortcut);
    fn autostart(&self) -> Result<bool, String>;
    fn set_autostart(&self, enabled: bool) -> Result<(), String>;
    // Fails, and leaves the file, where Windows would delete it for good.
    fn recycle_or_refuse(&self, path: &Path) -> palaclips_engine::Result<()>;
    fn copy_files(&self, paths: &[PathBuf]) -> palaclips_engine::Result<()>;

    fn watch_windows(
        &self,
        seen: Sender<ForegroundWindow>,
    ) -> palaclips_engine::Result<Box<dyn WindowWatch>> {
        let watch = ForegroundWatch::start(move |window| {
            seen.send(window).ok();
        })?;
        if !watch.sees_every_window() {
            return Err(EngineError::Io(std::io::Error::other("SetWinEventHook")));
        }
        Ok(Box::new(watch))
    }

    fn is_running(&self, exe_name: &str) -> bool {
        palaclips_engine::sources::is_running(exe_name)
    }

    // The graphics card that shows the screen of this target.
    fn output_adapter(&self, target: &CaptureTarget) -> Option<AdapterInfo> {
        palaclips_engine::capture::output_adapter(target)
    }

    fn display_map(
        &self,
        target: &CaptureTarget,
        active: Option<palaclips_engine::capture::ResolvedTarget>,
        same_target: bool,
    ) -> palaclips_engine::capture::DisplayMap {
        palaclips_engine::capture::display_map(target, active, same_target)
    }
}

mod bindings;
mod preferences;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use palaclips_engine::calibrate::Calibration;
use palaclips_engine::capture::{DisplayMap, PreviewCapture, ResolvedTarget};
use palaclips_engine::config::{CaptureTarget, EncoderChoice, StorageSettings, VideoSettings};
use palaclips_engine::encode::{AdapterInfo, EncoderInfo, capture_encoders};
use palaclips_engine::engine::{Engine, EngineHandle, LevelRate, track_descriptors};
use palaclips_engine::events::{EngineEvent, EngineState, Localized, Severity};
use palaclips_engine::library::{Library, LibraryWatch};
use palaclips_engine::record::Journal;
use palaclips_engine::{EngineConfig, EngineError, diagnostic, migrate, paths};

use crate::auto_arm::Passed;
use crate::compress::CompressQueue;
use crate::hotkeys::{HotkeyAction, Shortcut};
use crate::library::{LibraryState, PreviewedQuota};
use crate::settings::{self, Settings};
use crate::shell::{AppEvent, Shell, WindowWatch};
use crate::status::{ActiveAlert, AppStatus, TrackInfo, alert};
use crate::tray::TrayView;
use crate::view::discord::DiscordCopy;
use crate::{explorer, internal_error};

pub const MAX_PREVIEWS: usize = 12;
const LAST_WRITES: Duration = Duration::from_secs(3);
const LAST_EVENTS: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(crate) enum AppPaths {
    Installed,
    #[cfg(any(test, feature = "testing"))]
    Inside(PathBuf),
}

impl AppPaths {
    pub(crate) fn settings(&self) -> palaclips_engine::Result<PathBuf> {
        match self {
            Self::Installed => paths::settings_path(),
            #[cfg(any(test, feature = "testing"))]
            Self::Inside(dir) => Ok(dir.join("settings.json")),
        }
    }

    pub(crate) fn logs(&self) -> palaclips_engine::Result<PathBuf> {
        match self {
            Self::Installed => paths::log_dir(),
            #[cfg(any(test, feature = "testing"))]
            Self::Inside(dir) => Ok(dir.join("logs")),
        }
    }

    pub(crate) fn library_db(&self) -> palaclips_engine::Result<PathBuf> {
        match self {
            Self::Installed => paths::library_db(),
            #[cfg(any(test, feature = "testing"))]
            Self::Inside(dir) => Ok(dir.join("library.db")),
        }
    }

    pub(crate) fn thumbnails(&self) -> palaclips_engine::Result<PathBuf> {
        match self {
            Self::Installed => paths::thumbnail_dir(),
            #[cfg(any(test, feature = "testing"))]
            Self::Inside(dir) => Ok(dir.join("thumbnails")),
        }
    }

    pub(crate) fn copies(&self) -> palaclips_engine::Result<PathBuf> {
        match self {
            Self::Installed => paths::copies_dir(),
            #[cfg(any(test, feature = "testing"))]
            Self::Inside(dir) => Ok(dir.join("copies")),
        }
    }

    pub(crate) fn clips_root(
        &self,
        storage: &StorageSettings,
    ) -> palaclips_engine::Result<PathBuf> {
        match self {
            Self::Installed => storage.clips_root(),
            #[cfg(any(test, feature = "testing"))]
            Self::Inside(dir) => Ok(storage
                .clips_dir
                .clone()
                .unwrap_or_else(|| dir.join("default-clips"))),
        }
    }

    pub(crate) fn recordings(&self) -> Option<Journal> {
        match self {
            Self::Installed => Journal::open_default().ok(),
            #[cfg(any(test, feature = "testing"))]
            Self::Inside(dir) => Some(Journal::at(dir.join("recordings.json"))),
        }
    }
}

#[derive(Debug)]
struct Captured {
    config: EngineConfig,
    active: EncoderChoice,
    source: Option<ResolvedTarget>,
}

#[derive(Debug)]
pub struct AppCore {
    pub(crate) me: Weak<Self>,
    pub(crate) shell: Box<dyn Shell>,
    pub(crate) paths: AppPaths,
    pub(crate) isolated: bool,
    settings_path: Option<PathBuf>,
    settings_writable: bool,
    settings: Mutex<Settings>,
    shortcuts: Mutex<Vec<(HotkeyAction, Shortcut)>>,
    unavailable: Mutex<Vec<HotkeyAction>>,
    encoders: Mutex<Option<Vec<EncoderInfo>>>,
    previews: Mutex<HashMap<u32, PreviewCapture>>,
    next_preview: AtomicU32,
    performance_panel: AtomicBool,
    engine: Mutex<Option<Engine>>,
    handle: OnceLock<EngineHandle>,
    status: Mutex<AppStatus>,
    captured: Mutex<Option<Captured>>,
    pub(crate) library: Mutex<Option<Library>>,
    pub(crate) library_state: Mutex<LibraryState>,
    pub(crate) library_opening: Mutex<()>,
    pub(crate) library_watch: Mutex<Option<LibraryWatch>>,
    pub(crate) previewed_quota: Mutex<Option<PreviewedQuota>>,
    pub(crate) exports: Mutex<HashMap<u32, crate::export::Running>>,
    pub(crate) next_export: AtomicU32,
    pub(crate) compress: Mutex<CompressQueue>,
    pub(crate) compressed_unseen: Mutex<Vec<(String, u64)>>,
    pub(crate) discord: Mutex<DiscordCopy>,
    pub(crate) writers: Arc<()>,
    pub(crate) last_diagnostic: Mutex<Option<PathBuf>>,
    calibration: Mutex<LastCalibration>,
    pub(crate) cut: Mutex<Vec<Localized>>,
    pub(crate) tray: Mutex<Option<TrayView>>,
    pub(crate) game_watch: Mutex<Option<Box<dyn WindowWatch>>>,
    pub(crate) passed: Mutex<Passed>,
    events_heard: Mutex<Option<Receiver<()>>>,
}

#[derive(Debug, Default)]
struct LastCalibration {
    runs: bool,
    result: Option<Calibration>,
}

impl AppCore {
    pub fn start(
        shell: Box<dyn Shell>,
        log_problem: Option<Localized>,
    ) -> palaclips_engine::Result<Arc<Self>> {
        migrate_data();
        let (core, problem) = Self::load(shell, AppPaths::Installed);
        core.begin(log_problem.into_iter().chain(problem))?;
        Ok(core)
    }

    pub(crate) fn begin(
        self: &Arc<Self>,
        problems: impl IntoIterator<Item = Localized>,
    ) -> palaclips_engine::Result<()> {
        self.start_engine()?;
        self.warn_at_start(problems, diagnostic::windows_build());
        self.start_hotkeys();
        self.follow_games();
        Ok(())
    }

    pub(crate) fn warn_at_start(
        &self,
        problems: impl IntoIterator<Item = Localized>,
        windows_build: Option<u32>,
    ) {
        let too_old = diagnostic::windows_too_old(windows_build)
            .then(|| EngineError::UnsupportedWindowsBuild.localized());
        for problem in problems.into_iter().chain(too_old) {
            self.publish(alert(Severity::Warning, problem));
        }
    }

    pub(crate) fn load(shell: Box<dyn Shell>, paths: AppPaths) -> (Arc<Self>, Option<Localized>) {
        let settings_path = paths.settings().ok();
        let mut loaded = settings_path.as_deref().map_or_else(
            || settings::Loaded {
                settings: Settings::default(),
                writable: false,
                problem: Some(Localized::new("settings_dir_missing")),
            },
            settings::load,
        );
        loaded.settings.name_the_tracks();
        let core = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            shell,
            paths,
            isolated: paths::isolated_dir().is_some(),
            settings_path,
            settings_writable: loaded.writable,
            settings: Mutex::new(loaded.settings),
            shortcuts: Mutex::default(),
            unavailable: Mutex::default(),
            encoders: Mutex::default(),
            previews: Mutex::default(),
            next_preview: AtomicU32::new(1),
            performance_panel: AtomicBool::new(false),
            engine: Mutex::default(),
            handle: OnceLock::new(),
            status: Mutex::default(),
            captured: Mutex::default(),
            library: Mutex::default(),
            library_state: Mutex::default(),
            library_opening: Mutex::default(),
            library_watch: Mutex::default(),
            previewed_quota: Mutex::default(),
            exports: Mutex::default(),
            next_export: AtomicU32::new(1),
            compress: Mutex::default(),
            compressed_unseen: Mutex::default(),
            discord: Mutex::default(),
            writers: Arc::default(),
            last_diagnostic: Mutex::default(),
            calibration: Mutex::default(),
            cut: Mutex::default(),
            tray: Mutex::default(),
            game_watch: Mutex::default(),
            passed: Mutex::default(),
            events_heard: Mutex::default(),
        });
        (core, loaded.problem)
    }

    pub(crate) fn start_engine(self: &Arc<Self>) -> palaclips_engine::Result<()> {
        let config = self.config();
        let arm = self.arms_by_itself();
        let engine = Engine::start_with_journal(config.clone(), self.paths.recordings())?;
        let handle = engine.handle();
        if let Ok(mut status) = self.status.lock() {
            status.tracks = track_descriptors(&config)
                .into_iter()
                .map(TrackInfo::named)
                .collect();
        }
        self.handle.set(handle.clone()).ok();
        self.hear(engine.events().clone())?;
        if let Ok(mut slot) = self.engine.lock() {
            *slot = Some(engine);
        }
        if arm {
            handle.arm()?;
        } else {
            let first = self.onboarding_needed();
            tracing::info!(first, "replay left disarmed at the start");
        }
        Ok(())
    }

    // Nothing listens to the microphone before the first launch has asked for it.
    pub(crate) fn arms_by_itself(&self) -> bool {
        self.config().replay.arm_on_startup && !self.onboarding_needed()
    }

    fn hear(
        self: &Arc<Self>,
        events: impl IntoIterator<Item = EngineEvent> + Send + 'static,
    ) -> palaclips_engine::Result<()> {
        let (heard, all_heard) = channel::<()>();
        let core = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("palaclips-events".into())
            .spawn(move || {
                let _heard = heard;
                for event in events {
                    let Some(core) = core.upgrade() else { return };
                    core.receive(event);
                }
            })?;
        if let Ok(mut slot) = self.events_heard.lock() {
            *slot = Some(all_heard);
        }
        Ok(())
    }

    // What the engine says while it stops may be a failure, that nobody would hear after the app.
    fn wait_for_the_last_events(&self) {
        let heard = self.events_heard.lock().ok();
        if let Some(heard) = heard.and_then(|mut slot| slot.take())
            && heard.recv_timeout(LAST_EVENTS) == Err(RecvTimeoutError::Timeout)
        {
            tracing::warn!("the engine still had something to say when the app ended");
        }
    }

    pub fn engine(&self) -> palaclips_engine::Result<&EngineHandle> {
        self.handle.get().ok_or(EngineError::Stopped)
    }

    pub fn shutdown(&self) {
        self.stop_following_games();
        let engine = self.engine.lock().ok().and_then(|mut engine| engine.take());
        drop(engine);
        self.wait_for_the_last_events();
        self.tell_the_cut();
        self.stop_writing(LAST_WRITES);
    }

    pub(crate) fn receive(self: &Arc<Self>, event: EngineEvent) {
        if let EngineEvent::CaptureStarted {
            config,
            active_encoder,
            captured_source,
            ..
        } = &event
            && let Ok(mut captured) = self.captured.lock()
        {
            *captured = Some(Captured {
                config: (**config).clone(),
                active: *active_encoder,
                source: *captured_source,
            });
        }
        let armed_for = self.passed.lock().map(|mut passed| passed.note(&event));
        self.react(&event);
        self.publish(event);
        if let Ok(Some(game)) = armed_for {
            self.say_armed(&game);
        }
    }

    pub(crate) fn publish(&self, event: EngineEvent) {
        if let Ok(mut status) = self.status.lock() {
            status.apply(&event);
        }
        if matches!(
            event,
            EngineEvent::StateChanged { .. } | EngineEvent::PostRoll { .. }
        ) {
            self.refresh_tray();
        }
        self.shell.emit(&AppEvent::Engine(event));
    }

    pub(crate) fn clear_alert(&self, code: &'static str) {
        self.take_alert(code);
    }

    pub(crate) fn take_alert(&self, code: &'static str) -> Option<ActiveAlert> {
        let shown = |status: AppStatus| {
            status
                .alerts
                .into_iter()
                .find(|alert| alert.text.code == code)
        };
        let taken = self.status().ok().and_then(shown)?;
        self.publish(EngineEvent::AlertCleared { code });
        Some(taken)
    }

    pub fn status(&self) -> Result<AppStatus, Localized> {
        self.status
            .lock()
            .map(|status| status.clone())
            .map_err(|_| internal_error())
    }

    // During a recording, new settings only reach the capture once it is over.
    pub fn captured_config(&self) -> EngineConfig {
        let captured = self.captured.lock().ok();
        captured
            .and_then(|captured| captured.as_ref().map(|item| item.config.clone()))
            .unwrap_or_else(|| self.config())
    }

    pub fn active_encoder_for(&self, draft: &EngineConfig) -> Option<EncoderChoice> {
        let captured = self.captured.lock().ok()?;
        let Captured {
            config: saved,
            active,
            ..
        } = captured.as_ref()?;
        let same = |video: &VideoSettings| saved.capture == draft.capture && saved.video == *video;
        // A recording without the replay is captured in its own quality.
        let shown = same(&draft.video) || same(&draft.record_video());
        (shown && *active != EncoderChoice::Auto).then_some(*active)
    }

    pub fn output_adapter(&self, target: &CaptureTarget) -> Option<AdapterInfo> {
        self.shell.output_adapter(target)
    }

    pub fn display_map(&self, target: &CaptureTarget) -> DisplayMap {
        let live = self.state() != EngineState::Idle;
        let (source, same) = self
            .captured
            .lock()
            .ok()
            .and_then(|captured| {
                let item = captured.as_ref()?;
                Some((item.source, item.config.capture == *target))
            })
            .unwrap_or_default();
        self.shell
            .display_map(target, source.filter(|_| live), same)
    }

    pub fn state(&self) -> EngineState {
        self.status
            .lock()
            .map(|status| status.state)
            .unwrap_or_default()
    }

    pub fn calibrate(&self) -> Result<Calibration, Localized> {
        self.calibrate_with(|| self.engine().and_then(EngineHandle::calibrate))
    }

    // A window can close during the measure, or before its result is applied or ignored: the next one shows it again.
    pub(crate) fn calibrate_with(
        &self,
        measure: impl FnOnce() -> palaclips_engine::Result<Calibration>,
    ) -> Result<Calibration, Localized> {
        let refused = |error: EngineError| {
            Localized::new("calibration_failed").with("reason", error.localized())
        };
        let last = || self.calibration.lock().map_err(|_| internal_error());
        if std::mem::replace(&mut last()?.runs, true) {
            return Err(refused(EngineError::CalibrationBusy));
        }
        let answer = measure();
        let mut last = last()?;
        last.runs = false;
        if let Ok(calibration) = &answer {
            last.result = Some(calibration.clone());
        }
        answer.map_err(refused)
    }

    pub fn is_calibrating(&self) -> bool {
        self.calibration.lock().is_ok_and(|last| last.runs)
    }

    pub fn last_calibration(&self) -> Option<Calibration> {
        self.calibration.lock().ok()?.result.clone()
    }

    pub fn forget_calibration(&self) {
        if let Ok(mut last) = self.calibration.lock() {
            last.result = None;
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn encoders_cache(&self) -> std::sync::MutexGuard<'_, Option<Vec<EncoderInfo>>> {
        self.encoders.lock().expect("encoders")
    }

    pub fn encoders(&self) -> Result<Vec<EncoderInfo>, Localized> {
        if let Some(encoders) = self.encoders.lock().ok().and_then(|cache| cache.clone()) {
            return Ok(encoders);
        }
        let encoders = capture_encoders()?;
        if let Ok(mut cache) = self.encoders.lock() {
            *cache = Some(encoders.clone());
        }
        Ok(encoders)
    }
}

impl AppCore {
    pub fn add_preview(&self, preview: PreviewCapture) -> Result<u32, Localized> {
        let mut previews = self.previews.lock().map_err(|_| internal_error())?;
        if previews.len() >= MAX_PREVIEWS {
            return Err(Localized::new("too_many_previews"));
        }
        let id = self.next_preview.fetch_add(1, Ordering::Relaxed);
        previews.insert(id, preview);
        Ok(id)
    }

    pub fn stop_preview(&self, id: u32) {
        let removed = self
            .previews
            .lock()
            .ok()
            .and_then(|mut previews| previews.remove(&id));
        drop(removed);
    }

    pub fn stop_previews(&self) {
        let removed: Vec<_> = self
            .previews
            .lock()
            .map(|mut previews| previews.drain().map(|(_, preview)| preview).collect())
            .unwrap_or_default();
        drop(removed);
    }

    pub fn window_closed(&self) {
        self.stop_previews();
        self.performance_panel.store(false, Ordering::Relaxed);
    }

    pub fn set_level_rate(&self, rate: LevelRate) {
        if let Err(error) = self.engine().and_then(|engine| engine.set_level_rate(rate)) {
            tracing::warn!(%error, "audio levels not sent");
        }
    }

    pub fn set_performance_panel(&self, open: bool) {
        self.performance_panel.store(open, Ordering::Relaxed);
        self.apply_performance(true);
    }

    pub fn apply_performance(&self, visible: bool) {
        let enabled = visible && self.performance_panel.load(Ordering::Relaxed);
        if let Err(error) = self
            .engine()
            .and_then(|engine| engine.set_performance(enabled))
        {
            tracing::warn!(%error, "performance figures not sent");
        }
    }

    pub fn clips_root(&self) -> palaclips_engine::Result<PathBuf> {
        self.paths.clips_root(&self.config().storage)
    }

    pub fn open_clips_dir(&self) -> Result<(), Localized> {
        let root = self.clips_root()?;
        self.check_folder(&root)?;
        std::fs::create_dir_all(&root).map_err(|error| {
            Localized::new("clips_dir_not_created").with("detail", error.to_string())
        })?;
        explorer::open(&root)
    }
}

fn migrate_data() {
    match paths::data_dirs_to_migrate() {
        Ok(Some((old, new))) => {
            if let Err(error) = migrate::migrate_data(&old, &new) {
                tracing::warn!(%error, "the data could not be moved");
            }
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "data folders not found"),
    }
}

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::{Dismissed, fixed_in, focus_after_dismissal};
use palaclips_app_core::view::destination::{Destination, Navigation, View};
use palaclips_app_core::view::format::decibel_label;
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::leave_guard::{LeaveChoice, LeaveGuard, LeaveStep};
use palaclips_app_core::view::levels::Meters;
use palaclips_app_core::view::library::PendingRefresh;
use palaclips_app_core::view::performance::Measures;
use palaclips_app_core::view::quality_tabs::QualityTab;
use palaclips_app_core::view::status::{Action, PendingActions, quality_summary, recording_config};
use palaclips_app_core::view::time::Zone;
use palaclips_app_core::{AppCore, AppEvent};
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::{ReplayEstimate, estimate_replay};
use palaclips_engine::events::{EngineEvent, EngineState, Localized};
use palaclips_engine::library::ClipSummary;
use slint::{Global, Image, PlatformError, SharedString, Timer, TimerMode};

use crate::icons::Pixels;
use crate::rows::Rows;
use crate::status::{self, Picture, Scene};
use crate::ui::{AlertRow, ClipCard, Level, MainWindow, Shell, Status, Texts, TrackRow};
use crate::worker::Worker;
use crate::{motion, window};

const RECENT_CLIPS: usize = 12;
const METER_FRAME: Duration = Duration::from_millis(33);
const COUNTDOWN_TICK: Duration = Duration::from_millis(250);
const NOTICE: Duration = Duration::from_secs(6);
const SPOKEN_PEAKS: Duration = Duration::from_secs(2);

#[derive(Debug)]
enum LeaveAction {
    Open(Destination),
    Close,
}

#[derive(Default)]
struct Estimates {
    asked_for: Option<EngineConfig>,
    replay: Option<ReplayEstimate>,
    recording: Option<ReplayEstimate>,
}

#[derive(Default)]
struct State {
    navigation: Navigation,
    guard: LeaveGuard<LeaveAction>,
    pending: PendingActions,
    dismissed: Dismissed,
    meters: Meters,
    animated: bool,
    spoken_at: Option<Instant>,
    measures: Option<Measures>,
    clips: Option<Vec<Picture>>,
    fresh: Option<String>,
    saved: i32,
    storage: Option<StorageStatus>,
    estimates: Estimates,
    library: PendingRefresh,
    performance_open: bool,
    action_error: Option<Localized>,
    notice: Option<Localized>,
}

#[derive(Default)]
struct Models {
    alerts: Rows<AlertRow>,
    tracks: Rows<TrackRow>,
    levels: Rows<Level>,
    peaks: Rows<SharedString>,
    spoken_peaks: Rows<SharedString>,
    clips: Rows<ClipCard>,
}

#[derive(Default)]
struct Timers {
    meters: Timer,
    countdown: Timer,
    notice: Timer,
    library: Timer,
}

pub struct Page {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Worker,
    state: RefCell<State>,
    models: Models,
    timers: Timers,
}

impl Page {
    pub fn new(core: &Arc<AppCore>) -> Result<Rc<Self>, PlatformError> {
        let worker =
            Worker::start(core).map_err(|error| PlatformError::OtherError(error.into()))?;
        let page = Rc::new(Self {
            ui: MainWindow::new()?,
            core: core.clone(),
            worker,
            state: RefCell::default(),
            models: Models::default(),
            timers: Timers::default(),
        });
        page.state.borrow_mut().performance_open = core.performance_open();
        page.connect_models();
        page.connect_status();
        page.connect_shell();
        page.refresh();
        Ok(page)
    }

    pub fn ui(&self) -> &MainWindow {
        &self.ui
    }

    pub fn core(&self) -> &Arc<AppCore> {
        &self.core
    }

    pub fn start(self: &Rc<Self>) {
        self.load_library();
        self.apply_performance_panel();
    }

    pub fn may_close(&self) -> bool {
        let leave = self.state.borrow_mut().guard.leave(LeaveAction::Close);
        self.show_leave_request();
        leave.is_some()
    }

    pub fn receive(self: &Rc<Self>, event: AppEvent) {
        match event {
            AppEvent::Engine(event) => self.receive_engine(&event),
            AppEvent::ConfigChanged(_) | AppEvent::HotkeysChanged => self.refresh(),
            AppEvent::LibraryChanged(change) => {
                let now = Instant::now();
                let mut state = self.state.borrow_mut();
                state.library.push(change, now);
                let due_at = state.library.due_at().unwrap_or(now);
                drop(state);
                let page = Rc::downgrade(self);
                self.timers.library.start(
                    TimerMode::SingleShot,
                    due_at.saturating_duration_since(now),
                    move || with(&page, Self::load_changed_library),
                );
            }
            AppEvent::CompressChanged(_)
            | AppEvent::ExportProgress { .. }
            | AppEvent::ExportFinished { .. } => {}
        }
    }

    fn receive_engine(self: &Rc<Self>, event: &EngineEvent) {
        let mut state = self.state.borrow_mut();
        state.pending.apply(event);
        match event {
            EngineEvent::AudioLevels { levels } => {
                state.meters.push(levels, Instant::now());
                drop(state);
                self.start_meters();
                return;
            }
            EngineEvent::PerformanceStats { .. } => state.measures = Measures::read(event),
            EngineEvent::ClipSaved { path, .. } => {
                state.fresh = Some(path.clone());
                state.saved += 1;
                drop(state);
                self.load_library();
            }
            EngineEvent::StateChanged {
                state: EngineState::Idle,
            } => state.meters.clear(),
            EngineEvent::CaptureStarted { .. } | EngineEvent::SourceChanged { .. } => {
                state.estimates.asked_for = None;
            }
            EngineEvent::Alert { text, .. } if text.code == "recording_recovered" => {
                drop(state);
                self.load_library();
            }
            _ => {}
        }
        self.refresh();
    }

    fn load_changed_library(self: &Rc<Self>) {
        let changed = self.state.borrow_mut().library.take(Instant::now());
        if changed.is_some() {
            self.load_library();
        }
    }

    fn load_library(&self) {
        let known: Vec<(String, u64)> = self
            .state
            .borrow()
            .clips
            .iter()
            .flatten()
            .filter(|picture| picture.image.size().width > 0)
            .map(|Picture { clip, .. }| (clip.path.clone(), clip.modified_ms))
            .collect();
        self.worker.run(
            move |core| (read_clips(core, &known), read_storage(core)),
            |(clips, storage)| window::with_page(|page| page.library_loaded(clips, storage)),
        );
    }

    fn library_loaded(
        self: &Rc<Self>,
        clips: Vec<(ClipSummary, Option<Pixels>)>,
        storage: Option<StorageStatus>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            let mut shown = state.clips.take().unwrap_or_default();
            let pictures = clips
                .into_iter()
                .map(|(clip, pixels)| {
                    let image = match pixels {
                        Some(pixels) => Image::from_rgba8(pixels),
                        None => shown
                            .iter_mut()
                            .find(|picture| same_file(&picture.clip, &clip))
                            .map(|picture| std::mem::take(&mut picture.image))
                            .unwrap_or_default(),
                    };
                    Picture { clip, image }
                })
                .collect();
            state.clips = Some(pictures);
            state.storage = storage;
        }
        self.refresh();
    }

    fn estimate(&self, config: &EngineConfig) {
        let mut state = self.state.borrow_mut();
        if state.estimates.asked_for.as_ref() == Some(config) {
            return;
        }
        state.estimates.asked_for = Some(config.clone());
        drop(state);
        let config = config.clone();
        self.worker.run(
            move |_| {
                let recording = recording_config(&config);
                (
                    estimate_replay(&config).ok(),
                    recording.and_then(|config| estimate_replay(&config).ok()),
                )
            },
            |(replay, recording)| {
                window::with_page(|page| {
                    {
                        let mut state = page.state.borrow_mut();
                        state.estimates.replay = replay;
                        state.estimates.recording = recording;
                    }
                    page.refresh();
                });
            },
        );
    }

    fn refresh(self: &Rc<Self>) {
        let status = match self.core.status() {
            Ok(status) => status,
            Err(error) => {
                tracing::warn!(code = error.code, "état du moteur illisible");
                return;
            }
        };
        let language = self.core.language();
        let config = self.core.config();
        self.estimate(&config);
        Texts::get(&self.ui).set_language(language_index(language));

        let shown = Status::get(&self.ui);
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let scene = Scene {
            language,
            phase: state.pending.phase(&status),
            status: &status,
            config: &config,
        };
        let calendar = Calendar {
            language,
            zone: Zone::system(),
            now_ms: now_ms(),
        };
        let quality = |estimate: &Option<ReplayEstimate>, video| {
            estimate
                .as_ref()
                .map(|estimate| quality_summary(language, estimate, video))
        };
        shown.set_replay(scene.replay(
            quality(&state.estimates.replay, &config.video),
            calendar.now_ms,
        ));
        shown.set_recording(scene.recording(
            quality(&state.estimates.recording, &config.record_video()),
            state.pending.recording_locked(),
        ));
        shown.set_source(scene.source());
        shown.set_disk(scene.disk(state.storage.as_ref()));
        shown.set_performance(scene.performance(state.measures.as_ref()));
        shown.set_performance_open(state.performance_open);
        shown.set_saved_count(state.saved);

        let alerts = scene.alerts(&state.dismissed.visible(&status.alerts));
        self.models
            .alerts
            .update(alerts, |row| row.code.clone(), AlertRow::eq);
        state.meters.resize(status.tracks.len());
        self.draw_levels(state, language);
        self.models.tracks.replace(scene.tracks());
        if let Some(clips) = &state.clips {
            let cards = scene.clips(clips, state.fresh.as_deref(), &calendar);
            self.models
                .clips
                .update(cards, |card| card.path.clone(), status::same_card);
        }
        shown.set_clips_loaded(state.clips.is_some());
        self.show_messages(&shown, state, language);
        self.follow_countdown(status.clip_ends_at_ms.is_some());
    }

    fn show_messages(&self, shown: &Status<'_>, state: &State, language: Language) {
        let hotkeys = self.core.hotkeys();
        let (before, after) = status::empty_hint(language, hotkeys.save_replay.is_some());
        shown.set_empty_before(before.into());
        shown.set_empty_after(after.into());
        shown.set_save_keys(hotkeys.save_replay.unwrap_or_default().into());
        shown.set_record_keys(hotkeys.toggle_recording.unwrap_or_default().into());
        let render = |message: &Option<Localized>| -> SharedString {
            message
                .as_ref()
                .map(|message| i18n::render(language, message))
                .unwrap_or_default()
                .into()
        };
        shown.set_action_error(render(&state.action_error));
        shown.set_notice(render(&state.notice));
    }

    fn follow_countdown(self: &Rc<Self>, counting: bool) {
        let timer = &self.timers.countdown;
        if !counting {
            timer.stop();
        } else if !timer.running() {
            let page = Rc::downgrade(self);
            timer.start(TimerMode::Repeated, COUNTDOWN_TICK, move || {
                with(&page, Self::refresh);
            });
        }
    }

    fn start_meters(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        if self.timers.meters.running() || state.navigation.view() != View::Status {
            return;
        }
        state.animated = motion::allowed();
        let page = Rc::downgrade(self);
        self.timers
            .meters
            .start(TimerMode::Repeated, METER_FRAME, move || {
                with(&page, Self::step_meters);
            });
    }

    fn step_meters(self: &Rc<Self>) {
        let language = self.core.language();
        let mut state = self.state.borrow_mut();
        let animated = state.animated;
        let moving = state.meters.draw(Instant::now(), animated);
        if !moving || state.navigation.view() != View::Status {
            self.timers.meters.stop();
            state.spoken_at = None;
        }
        self.draw_levels(&mut state, language);
    }

    fn draw_levels(&self, state: &mut State, language: Language) {
        let meters = state.meters.all();
        let levels = meters.iter().map(|meter| Level {
            fill: meter.fill() as f32,
            hold: meter.hold() as f32,
        });
        self.models.levels.replace(levels.collect());
        let peaks: Vec<SharedString> = meters
            .iter()
            .map(|meter| decibel_label(language, meter.shown_db()).into())
            .collect();
        // A screen reader reads a value again at each change: it gets a slower copy.
        let now = Instant::now();
        let due = state
            .spoken_at
            .is_none_or(|spoken_at| now.duration_since(spoken_at) >= SPOKEN_PEAKS);
        if due {
            state.spoken_at = Some(now);
            self.models.spoken_peaks.replace(peaks.clone());
        }
        self.models.peaks.replace(peaks);
    }

    fn run(self: &Rc<Self>, action: Action) {
        let done = self.core.engine().and_then(|engine| match action {
            Action::Arm => engine.arm(),
            Action::Disarm => engine.disarm(),
            Action::Save => engine.save_replay(),
            Action::FinishClip => engine.finish_clip(),
            Action::StartRecording => engine.start_recording(),
            Action::StopRecording => engine.stop_recording(),
        });
        {
            let mut state = self.state.borrow_mut();
            match &done {
                Ok(()) => state.pending.started(action),
                Err(_) => state.pending.refused(),
            }
            state.action_error = done.err().map(|error| error.localized());
        }
        self.refresh();
    }

    fn toggle_recording(self: &Rc<Self>) {
        self.run(if self.core.state() == EngineState::Recording {
            Action::StopRecording
        } else {
            Action::StartRecording
        });
    }

    fn toggle_replay(self: &Rc<Self>) {
        self.run(if self.core.state() == EngineState::Idle {
            Action::Arm
        } else {
            Action::Disarm
        });
    }

    fn dismiss(self: &Rc<Self>, code: &str) -> Option<usize> {
        let alerts = self.core.status().ok()?.alerts;
        let mut state = self.state.borrow_mut();
        let visible = state.dismissed.visible(&alerts);
        let index = visible.iter().position(|alert| alert.text.code == code)?;
        let (alert, left) = (visible[index], visible.len() - 1);
        state.dismissed.dismiss(alert);
        drop(state);
        self.refresh();
        focus_after_dismissal(index, left)
    }

    fn open(self: &Rc<Self>, destination: Destination) {
        let mut state = self.state.borrow_mut();
        let allowed = if state.navigation.leaves_page(&destination) {
            state.guard.leave(LeaveAction::Open(destination))
        } else {
            Some(LeaveAction::Open(destination))
        };
        drop(state);
        self.show_leave_request();
        if let Some(action) = allowed {
            self.follow(action);
        }
    }

    fn follow(self: &Rc<Self>, action: LeaveAction) {
        match action {
            LeaveAction::Close => crate::app::on_main_thread(window::close),
            LeaveAction::Open(destination) => {
                let mut state = self.state.borrow_mut();
                state.navigation.open(&destination);
                let view = state.navigation.view();
                drop(state);
                let index = View::ALL.iter().position(|known| *known == view);
                Shell::get(&self.ui).set_view(index.unwrap_or_default() as i32);
                self.apply_performance_panel();
                self.refresh();
            }
        }
    }

    fn choose(self: &Rc<Self>, choice: LeaveChoice) {
        let step = self.state.borrow_mut().guard.choose(choice);
        let action = match step {
            LeaveStep::Wait => None,
            LeaveStep::Apply(_) => self.state.borrow_mut().guard.applied(false),
            LeaveStep::Discard { then, .. } => Some(then),
        };
        self.show_leave_request();
        if let Some(action) = action {
            self.follow(action);
        }
    }

    fn show_leave_request(&self) {
        let changes = self.state.borrow().guard.asking();
        Shell::get(&self.ui).set_leave(status::leave_request(
            self.core.language(),
            changes.as_deref(),
        ));
    }

    fn open_clip(self: &Rc<Self>, path: String) {
        self.notify(None);
        self.worker.run(
            move |core| core.get_clip(&path).map(|_| path),
            |found| {
                window::with_page(|page| match found {
                    Ok(path) => page.open(Destination::clip(&path)),
                    Err(error) => page.notify(Some(error)),
                });
            },
        );
    }

    fn notify(self: &Rc<Self>, notice: Option<Localized>) {
        let shown = notice.is_some();
        self.state.borrow_mut().notice = notice;
        self.refresh();
        if shown {
            let page = Rc::downgrade(self);
            self.timers
                .notice
                .start(TimerMode::SingleShot, NOTICE, move || {
                    with(&page, |page| page.notify(None));
                });
        } else {
            self.timers.notice.stop();
        }
    }

    fn toggle_performance(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        state.performance_open = !state.performance_open;
        let open = state.performance_open;
        drop(state);
        let saved = self
            .core
            .update(|settings| settings.performance_open = open);
        if let Err(error) = saved {
            tracing::warn!(code = error.code, "ouverture du panneau non retenue");
        }
        self.apply_performance_panel();
        self.refresh();
    }

    fn apply_performance_panel(&self) {
        let mut state = self.state.borrow_mut();
        let open = state.performance_open && state.navigation.view() == View::Status;
        if !open {
            state.measures = None;
        }
        drop(state);
        self.core.set_performance_panel(open);
    }

    fn connect_models(&self) {
        let status = Status::get(&self.ui);
        status.set_alerts(self.models.alerts.model());
        status.set_tracks(self.models.tracks.model());
        status.set_levels(self.models.levels.model());
        status.set_peaks(self.models.peaks.model());
        status.set_spoken_peaks(self.models.spoken_peaks.model());
        status.set_clips(self.models.clips.model());
        connect_texts(&self.ui);
        let views: Vec<SharedString> = View::ALL
            .iter()
            .map(|view| view.name_key().into())
            .collect();
        Shell::get(&self.ui).set_views(views.as_slice().into());
    }

    fn connect_status(self: &Rc<Self>) {
        let status = Status::get(&self.ui);
        status.on_save(self.handler(|page| page.run(Action::Save)));
        status.on_finish_clip(self.handler(|page| page.run(Action::FinishClip)));
        status.on_toggle_replay(self.handler(Self::toggle_replay));
        status.on_toggle_recording(self.handler(Self::toggle_recording));
        status.on_toggle_performance(self.handler(Self::toggle_performance));
        status.on_open_replay_quality(
            self.handler(|page| page.open(Destination::quality(QualityTab::Replay))),
        );
        status.on_open_recording_quality(
            self.handler(|page| page.open(Destination::quality(QualityTab::Recording))),
        );
        status.on_open_source(self.handler(|page| page.open(Destination::page(View::Capture))));
        status.on_open_audio(self.handler(|page| page.open(Destination::page(View::Audio))));
        let page = Rc::downgrade(self);
        status.on_open_fix(move |code| {
            with(&page, |page| {
                if let Some(destination) = fixed_in(&code) {
                    page.open(destination);
                }
            });
        });
        let page = Rc::downgrade(self);
        status.on_dismiss(move |code| {
            let next = page.upgrade().and_then(|page| page.dismiss(&code));
            next.map_or(-1, |index| index as i32)
        });
        let page = Rc::downgrade(self);
        status.on_open_clip(move |path| with(&page, |page| page.open_clip(path.into())));
    }

    fn connect_shell(self: &Rc<Self>) {
        let shell = Shell::get(&self.ui);
        let page = Rc::downgrade(self);
        shell.on_open_view(move |index| {
            let view = usize::try_from(index)
                .ok()
                .and_then(|index| View::ALL.get(index));
            with(&page, |page| {
                if let Some(view) = view {
                    page.open(Destination::page(*view));
                }
            });
        });
        shell.on_stay(self.handler(|page| page.choose(LeaveChoice::Stay)));
        shell.on_discard(self.handler(|page| page.choose(LeaveChoice::Discard)));
        shell.on_apply(self.handler(|page| page.choose(LeaveChoice::Apply)));
    }

    fn handler(self: &Rc<Self>, action: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let page = Rc::downgrade(self);
        move || with(&page, &action)
    }
}

fn with(page: &Weak<Page>, action: impl FnOnce(&Rc<Page>)) {
    if let Some(page) = page.upgrade() {
        action(&page);
    }
}

pub fn connect_texts(ui: &MainWindow) {
    Texts::get(ui).on_find(|key, language| {
        let language = if language == language_index(Language::En) {
            Language::En
        } else {
            Language::Fr
        };
        i18n::text(language, &key).into()
    });
}

pub fn language_index(language: Language) -> i32 {
    match language {
        Language::Fr => 0,
        Language::En => 1,
    }
}

fn same_file(a: &ClipSummary, b: &ClipSummary) -> bool {
    a.path == b.path && a.modified_ms == b.modified_ms
}

fn read_clips(core: &AppCore, known: &[(String, u64)]) -> Vec<(ClipSummary, Option<Pixels>)> {
    let clips = core.recent_clips(RECENT_CLIPS).unwrap_or_else(|error| {
        tracing::warn!(code = error.code, "derniers clips illisibles");
        Vec::new()
    });
    clips
        .into_iter()
        .map(|clip| {
            let already = known
                .iter()
                .any(|(path, modified_ms)| *path == clip.path && *modified_ms == clip.modified_ms);
            let pixels = (!already).then(|| status::thumbnail(&clip)).flatten();
            (clip, pixels)
        })
        .collect()
}

fn read_storage(core: &AppCore) -> Option<StorageStatus> {
    core.storage_status()
        .inspect_err(|error| tracing::warn!(code = error.code, "espace disque illisible"))
        .ok()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

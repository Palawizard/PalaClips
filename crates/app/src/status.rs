use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::actions::{Action, recording_toggle, replay_toggle};
use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::status::unix_millis;
use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::{focus_after_removal, sentence};
use palaclips_app_core::view::format::decibel_label;
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::status::{QualitySummary, recording_config};
use palaclips_app_core::view::time::Zone;
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::{ReplayEstimate, estimate_replay};
use palaclips_engine::events::{EngineEvent, Localized};
use slint::{ComponentHandle, Global, Model, SharedString, Timer, TimerMode};

use crate::rows::Rows;
use crate::tiles::thumbnail;
use crate::ui::{AlertRow, ClipCard, HintWord, Level, MainWindow, Motion, Status, TrackRow};
use crate::window;
use crate::worker::Worker;

mod messages;
mod scene;
mod state;

use scene::Scene;
use state::{ReadClips, State, Thumbnail};

const RECENT_CLIPS: usize = 12;
const METER_FRAME: Duration = Duration::from_millis(33);
const COUNTDOWN_TICK: Duration = Duration::from_millis(250);
const NOTICE: Duration = Duration::from_secs(6);
const SPOKEN_PEAKS: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Models {
    alerts: Rows<AlertRow>,
    tracks: Rows<TrackRow>,
    levels: Rows<Level>,
    peaks: Rows<SharedString>,
    spoken_peaks: Rows<SharedString>,
    clips: Rows<ClipCard>,
    empty_words: Rows<HintWord>,
}

#[derive(Default)]
struct Timers {
    meters: Timer,
    countdown: Timer,
    notice: Timer,
    library: Timer,
}

pub struct StatusPage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    shown: Cell<bool>,
    state: RefCell<State>,
    models: Models,
    timers: Timers,
}

impl StatusPage {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>, worker: &Rc<Worker>) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            shown: Cell::new(true),
            state: RefCell::default(),
            models: Models::default(),
            timers: Timers::default(),
        });
        page.state.borrow_mut().performance_open = core.performance_open();
        page.connect_models();
        page.connect_actions();
        page
    }

    pub fn start(&self) {
        self.load_library();
        self.apply_performance_panel();
    }

    pub fn show(self: &Rc<Self>) {
        self.shown.set(true);
        self.apply_performance_panel();
        self.refresh();
        self.move_meters();
    }

    pub fn hide(&self) {
        if !self.shown.replace(false) {
            return;
        }
        self.timers.countdown.stop();
        Status::get(&self.ui).set_held_line(SharedString::new());
        let mut state = self.state.borrow_mut();
        state.meters.resize(0);
        state.fresh = None;
        drop(state);
        self.apply_performance_panel();
    }

    pub fn receive(self: &Rc<Self>, event: &EngineEvent) {
        let reaction = self.state.borrow_mut().receive(event, Instant::now());
        if reaction.clips {
            self.load_library();
        }
        if reaction.page {
            self.refresh();
        }
        if reaction.meters {
            self.move_meters();
        }
    }

    pub fn library_changed(self: &Rc<Self>, change: LibraryChange) {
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

    fn load_library(&self) {
        let shown = self.state.borrow().shown_thumbnails();
        self.worker.run(
            move |core| (read_clips(core, &shown), read_storage(core)),
            |(clips, storage)| {
                window::with_page(|page| page.status().library_loaded(clips, storage))
            },
        );
    }

    fn library_loaded(self: &Rc<Self>, clips: ReadClips, storage: Option<StorageStatus>) {
        let complete = {
            let mut state = self.state.borrow_mut();
            state.storage = storage;
            state.clips_read(clips)
        };
        if !complete {
            self.load_library();
        }
        self.refresh();
    }

    fn load_changed_library(self: &Rc<Self>) {
        let changed = self.state.borrow_mut().library.take(Instant::now());
        if changed.is_some() {
            self.load_library();
        }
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
                    read_estimate(&config),
                    recording.as_ref().and_then(read_estimate),
                )
            },
            |(replay, recording)| {
                window::with_page(|page| page.status().estimated(replay, recording));
            },
        );
    }

    fn estimated(
        self: &Rc<Self>,
        replay: Option<ReplayEstimate>,
        recording: Option<ReplayEstimate>,
    ) {
        let mut state = self.state.borrow_mut();
        state.estimates.replay = replay;
        state.estimates.recording = recording;
        drop(state);
        self.refresh();
    }

    pub fn refresh(self: &Rc<Self>) {
        self.show_keys(self.core.language());
        if self.shown.get() {
            self.draw();
        } else if let Ok(status) = self.core.status() {
            // An alert that goes away and comes back while the page is hidden has to be shown again.
            let mut state = self.state.borrow_mut();
            state.dismissed.forget_gone(&status.alerts);
        }
    }

    fn draw(self: &Rc<Self>) {
        let language = self.core.language();
        let status = match self.core.status() {
            Ok(status) => status,
            Err(error) => {
                tracing::warn!(code = error.code, "état du moteur illisible");
                let message = sentence(&i18n::render(language, &error));
                Status::get(&self.ui).set_action_error(message.into());
                return;
            }
        };
        let config = self.core.config();
        self.estimate(&config);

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
            now_ms: unix_millis(),
        };
        let quality = |estimate: &Option<ReplayEstimate>, video| {
            estimate
                .as_ref()
                .map(|estimate| QualitySummary::new(language, estimate, video))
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
        self.keep_focus(
            &self.models.alerts,
            |row| &row.code,
            || {
                self.models
                    .alerts
                    .update(alerts, |row| row.code.clone(), AlertRow::eq);
            },
        );
        state.meters.resize(status.tracks.len());
        self.draw_levels(state, language);
        self.models.tracks.replace(scene.tracks());
        if let Some(clips) = &state.clips {
            let cards = scene.clips(clips, state.fresh.as_deref(), &calendar);
            self.keep_focus(
                &self.models.clips,
                |card| &card.path,
                || {
                    self.models
                        .clips
                        .update(cards, |card| card.path.clone(), scene::same_card);
                },
            );
        }
        shown.set_clips_loaded(state.clips.is_some());
        self.show_messages(&shown, state, language);
        self.follow_countdown(status.clip_ends_at_ms.is_some());
    }

    // The focus goes to a line next to the one it was on when that one leaves, else to the tracks.
    fn keep_focus<T: Clone + 'static>(
        &self,
        rows: &Rows<T>,
        key: impl Fn(&T) -> &SharedString,
        update: impl FnOnce(),
    ) {
        let keys = || -> Vec<SharedString> {
            let rows = rows.model();
            rows.iter().map(|row| key(&row).clone()).collect()
        };
        let shown = Status::get(&self.ui);
        let held = shown.get_held_line();
        let before = keys().iter().position(|key| *key == held);
        update();
        let left = keys();
        let Some(index) = before.filter(|_| !left.contains(&held)) else {
            return;
        };
        shown.set_held_line(SharedString::new());
        match focus_after_removal(index, left.len()) {
            Some(next) => shown.set_focus_asked(left[next].clone()),
            None => shown.set_tracks_asked(true),
        }
    }

    pub fn focus_clip(&self, path: &str) {
        let clips = self.models.clips.model();
        if clips.iter().any(|clip| clip.path == path) {
            Status::get(&self.ui).set_focus_asked(path.into());
        }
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

    pub fn set_focused(self: &Rc<Self>, focused: bool) {
        self.state.borrow_mut().in_background = !focused;
        if focused {
            self.move_meters();
        }
    }

    fn move_meters(self: &Rc<Self>) {
        if !self.shown.get() {
            return;
        }
        if self.state.borrow().in_background {
            self.step_meters();
        } else if !self.timers.meters.running() {
            let page = Rc::downgrade(self);
            self.timers
                .meters
                .start(TimerMode::Repeated, METER_FRAME, move || {
                    with(&page, Self::step_meters);
                });
        }
    }

    fn step_meters(self: &Rc<Self>) {
        let language = self.core.language();
        let mut state = self.state.borrow_mut();
        let animated = Motion::get(&self.ui).get_allowed() && !state.in_background;
        let moving = state.meters.draw(Instant::now(), animated) && self.shown.get();
        if !moving {
            state.spoken_at = None;
        }
        if !moving || state.in_background {
            self.timers.meters.stop();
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
        let due = self.models.spoken_peaks.len() != peaks.len()
            || state
                .spoken_at
                .is_none_or(|spoken_at| now.duration_since(spoken_at) >= SPOKEN_PEAKS);
        if due {
            state.spoken_at = Some(now);
            self.models.spoken_peaks.replace(peaks.clone());
        }
        self.models.peaks.replace(peaks);
    }

    fn run(self: &Rc<Self>, action: Action) {
        let done = self.core.run(action);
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

    fn dismiss(self: &Rc<Self>, code: &str) {
        if let Ok(status) = self.core.status() {
            let mut alerts = status.alerts.iter();
            if let Some(alert) = alerts.find(|alert| alert.text.code == code) {
                self.state.borrow_mut().dismissed.dismiss(alert);
            }
        }
        self.refresh();
    }

    pub fn notify(self: &Rc<Self>, notice: Option<Localized>) {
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
        let open = state.performance_open && self.shown.get();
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
        status.set_empty_words(self.models.empty_words.model());
    }

    fn connect_actions(self: &Rc<Self>) {
        let status = Status::get(&self.ui);
        let does = |wanted: fn(&AppCore) -> Action| {
            let page = Rc::downgrade(self);
            move || with(&page, |page| page.run(wanted(&page.core)))
        };
        status.on_save(does(|_| Action::Save));
        status.on_finish_clip(does(|_| Action::FinishClip));
        status.on_toggle_replay(does(|core| replay_toggle(core.state())));
        status.on_toggle_recording(does(|core| recording_toggle(core.state())));
        let page = Rc::downgrade(self);
        status.on_toggle_performance(move || with(&page, Self::toggle_performance));
        let page = Rc::downgrade(self);
        status.on_dismiss(move |code| with(&page, |page| page.dismiss(&code)));
    }
}

fn with(page: &Weak<StatusPage>, action: impl FnOnce(&Rc<StatusPage>)) {
    if let Some(page) = page.upgrade() {
        action(&page);
    }
}

fn read_clips(core: &AppCore, shown: &[(String, u64)]) -> ReadClips {
    let clips = core
        .recent_clips(RECENT_CLIPS)
        .inspect_err(|error| tracing::warn!(code = error.code, "derniers clips illisibles"))?;
    let read = clips.into_iter().map(|clip| {
        let already = shown
            .iter()
            .any(|(path, modified_ms)| *path == clip.path && *modified_ms == clip.modified_ms);
        let thumbnail = if already {
            Thumbnail::Shown
        } else {
            Thumbnail::Read(thumbnail(clip.thumbnail.as_deref()))
        };
        (clip, thumbnail)
    });
    Ok(read.collect())
}

fn read_estimate(config: &EngineConfig) -> Option<ReplayEstimate> {
    estimate_replay(config)
        .inspect_err(|error| tracing::warn!(%error, "qualité de la capture non estimée"))
        .ok()
}

fn read_storage(core: &AppCore) -> Option<StorageStatus> {
    core.storage_status()
        .inspect_err(|error| tracing::warn!(code = error.code, "espace disque illisible"))
        .ok()
}

#[cfg(test)]
mod tests;

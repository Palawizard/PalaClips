use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::actions::{Action, recording_toggle, replay_toggle};
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::{NOTICE, focus_after_removal, message};
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::status::{QualitySummary, recording_config};
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::{ReplayEstimate, estimate_replay};
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::library::ClipSummary;
use slint::{ComponentHandle, Global, Model, SharedString, Timer, TimerMode};

use crate::meters::LevelMeters;
use crate::pictures::{self, Pictures};
use crate::rows::Rows;
use crate::ui::{AlertRow, ClipCard, HintWord, MainWindow, Status, TrackRow};
use crate::window;
use crate::wiring::with;
use crate::worker::Worker;

mod messages;
mod scene;
mod state;

use scene::Scene;
use state::State;

const RECENT_CLIPS: usize = 12;
const COUNTDOWN_TICK: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Models {
    alerts: Rows<AlertRow>,
    tracks: Rows<TrackRow>,
    clips: Rows<ClipCard>,
    empty_words: Rows<HintWord>,
}

#[derive(Default)]
struct Timers {
    countdown: Timer,
    notice: Timer,
    library: Timer,
}

pub struct StatusPage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    meters: Rc<LevelMeters>,
    shown: Cell<bool>,
    state: RefCell<State>,
    pictures: RefCell<Pictures>,
    models: Models,
    timers: Timers,
}

impl StatusPage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        meters: &Rc<LevelMeters>,
    ) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            meters: meters.clone(),
            shown: Cell::new(true),
            state: RefCell::default(),
            pictures: RefCell::default(),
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
    }

    pub fn hide(&self) {
        if !self.shown.replace(false) {
            return;
        }
        self.timers.countdown.stop();
        Status::get(&self.ui).set_held_line(SharedString::new());
        self.state.borrow_mut().fresh = None;
        self.apply_performance_panel();
    }

    pub fn receive(self: &Rc<Self>, event: &EngineEvent) {
        let reaction = self.state.borrow_mut().receive(event);
        if reaction.clips {
            self.load_library();
        }
        if reaction.page {
            self.refresh();
        }
    }

    pub fn library_changed(self: &Rc<Self>, change: LibraryChange) {
        let wait = self.state.borrow_mut().library.push(change, Instant::now());
        let page = Rc::downgrade(self);
        let load = move || with(&page, Self::load_changed_library);
        self.timers.library.start(TimerMode::SingleShot, wait, load);
    }

    fn load_library(&self) {
        self.worker.run(
            |core| (read_clips(core), read_storage(core)),
            |(clips, storage)| {
                window::with_page(|page| page.status().library_loaded(clips, storage))
            },
        );
    }

    fn library_loaded(
        self: &Rc<Self>,
        clips: Result<Vec<ClipSummary>, Localized>,
        storage: Option<StorageStatus>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.storage = storage;
            state.clips.answered(clips);
        }
        self.pictures.borrow_mut().forget_the_unreadable();
        self.read_pictures();
        self.refresh();
    }

    // Even while the page is hidden, so that it comes back with its pictures.
    fn read_pictures(&self) {
        let thumbnails = self.state.borrow().thumbnails();
        let mut pictures = self.pictures.borrow_mut();
        pictures.keep_only(&thumbnails);
        let batch = pictures.next_batch(&thumbnails);
        if !batch.is_empty() {
            self.worker.run(
                move |_| pictures::read_batch(batch),
                |read| window::with_page(|page| page.status().pictures_read(read)),
            );
        }
    }

    fn pictures_read(self: &Rc<Self>, read: pictures::Batch) {
        self.pictures.borrow_mut().read(read);
        self.read_pictures();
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
                let message = message(language, &error);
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
        let calendar = Calendar::now(language);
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
        self.meters.resize(status.tracks.len());
        self.models.tracks.replace(scene.tracks());
        if state.clips.is_known() {
            let clips = state.clips.items();
            let pictures = self.pictures.borrow();
            let cards = scene.clips(clips, &pictures, state.fresh.as_deref(), &calendar);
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
        shown.set_clips_loaded(state.clips.is_known());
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

fn read_clips(core: &AppCore) -> Result<Vec<ClipSummary>, Localized> {
    core.recent_clips(RECENT_CLIPS)
        .inspect_err(|error| tracing::warn!(code = error.code, "derniers clips illisibles"))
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

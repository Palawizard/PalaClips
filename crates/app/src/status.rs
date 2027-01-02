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
use palaclips_app_core::view::status::QualitySummary;
use palaclips_app_core::view::tracks::track_line;
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::ReplayEstimate;
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::library::ClipSummary;
use slint::{ComponentHandle, Global, Model, SharedString, Timer, TimerMode};

use crate::estimates::{Measured, measure};
use crate::meters::LevelMeters;
use crate::pictures::{Holder, Pictures};
use crate::rows::Rows;
use crate::ui::{AlertRow, ClipCard, HintWord, MainWindow, MenuRow, Status, TrackRow};
use crate::window;
use crate::wiring::with;
use crate::worker::Worker;

mod clips;
mod messages;
pub(crate) mod scene;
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
    menu: Rows<MenuRow>,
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
    pictures: Rc<Pictures>,
    models: Models,
    timers: Timers,
}

impl StatusPage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        meters: &Rc<LevelMeters>,
        pictures: &Rc<Pictures>,
    ) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            meters: meters.clone(),
            shown: Cell::new(true),
            state: RefCell::default(),
            pictures: pictures.clone(),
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
        let shown = Status::get(&self.ui);
        shown.set_held_line(SharedString::new());
        shown.set_dismiss_all_held(false);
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

    pub fn load_library(&self) {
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
        self.pictures.forget_the_unreadable();
        // Even while the page is hidden, so that it comes back with its pictures.
        let thumbnails = self.state.borrow().thumbnails();
        self.pictures.show(Holder::Status, &thumbnails);
        self.refresh();
    }

    fn load_changed_library(self: &Rc<Self>) {
        let changed = self.state.borrow_mut().library.take(Instant::now());
        if changed.is_some() {
            self.load_library();
        }
    }

    fn estimate(&self, config: &EngineConfig) {
        if self.state.borrow_mut().estimates.ask(config) {
            let config = config.clone();
            self.worker.run(
                move |_| measure(&config),
                |measured| window::with_page(|page| page.status().estimated(measured)),
            );
        }
    }

    fn estimated(self: &Rc<Self>, measured: Measured) {
        self.state.borrow_mut().estimates.answered(measured);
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
                tracing::warn!(code = error.code, "the engine status can not be read");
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
            |row| &row.key,
            || {
                self.models
                    .alerts
                    .update(alerts, |row| row.key.clone(), AlertRow::eq);
            },
        );
        self.leave_dismiss_all();
        self.meters.resize(status.tracks.len());
        self.models.tracks.replace(scene.tracks());
        if state.clips.is_known() {
            let clips = state.clips.items();
            let cards = scene.clips(clips, &self.pictures, state.fresh.as_deref(), &calendar);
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
        self.follow_countdown(status.has_a_clip_running());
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

    // Its button leaves with the last alert but one.
    fn leave_dismiss_all(&self) {
        let shown = Status::get(&self.ui);
        let alerts = self.models.alerts.model();
        if alerts.row_count() > 1 || !shown.get_dismiss_all_held() {
            return;
        }
        shown.set_dismiss_all_held(false);
        match alerts.row_data(0) {
            Some(alert) => shown.set_focus_asked(alert.key),
            None => shown.set_tracks_asked(true),
        }
    }

    // False when the clip is not among the last ones.
    pub fn focus_clip(&self, path: &str) -> bool {
        let clips = self.models.clips.model();
        let listed = clips.iter().any(|clip| clip.path == path);
        if listed {
            Status::get(&self.ui).set_focus_asked(path.into());
        }
        listed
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

    fn dismiss(self: &Rc<Self>, key: &str) {
        if let Ok(status) = self.core.status() {
            let mut alerts = status.alerts.iter();
            if let Some(alert) = alerts.find(|alert| alert.key() == key) {
                self.state.borrow_mut().dismissed.dismiss(alert);
            }
        }
        self.refresh();
    }

    fn dismiss_all(self: &Rc<Self>) {
        if let Ok(status) = self.core.status() {
            // One that came since the page was drawn has not been seen.
            let seen: Vec<_> = self
                .models
                .alerts
                .model()
                .iter()
                .map(|alert| alert.key)
                .collect();
            let mut state = self.state.borrow_mut();
            let alerts = status.alerts.iter();
            for alert in alerts.filter(|alert| seen.iter().any(|key| *key == alert.key())) {
                state.dismissed.dismiss(alert);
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
            tracing::warn!(code = error.code, "opening of the panel not remembered");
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

    fn track_line(&self, track: &TrackRow, peak: &str) -> String {
        let name = format!("{} {}", track.number, track.title);
        let language = self.core.language();
        track_line(language, &name, peak, &track.state, &track.source)
    }

    fn connect_models(&self) {
        let status = Status::get(&self.ui);
        status.set_alerts(self.models.alerts.model());
        status.set_tracks(self.models.tracks.model());
        status.set_clips(self.models.clips.model());
        status.set_menu(self.models.menu.model());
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
        status.on_track_line(move |track, peak| {
            let line = page.upgrade().map(|page| page.track_line(&track, &peak));
            line.unwrap_or_default().into()
        });
        let page = Rc::downgrade(self);
        status.on_dismiss(move |key| with(&page, |page| page.dismiss(&key)));
        let page = Rc::downgrade(self);
        status.on_dismiss_all(move || with(&page, Self::dismiss_all));
        let page = Rc::downgrade(self);
        status.on_open_menu(move |path| with(&page, |page| page.open_menu(&path)));
        let page = Rc::downgrade(self);
        status.on_drag_clip(move |path| with(&page, |page| page.drag_clip(path.into())));
        let page = Rc::downgrade(self);
        status.on_clip_key(move |path, event| {
            let page = page.upgrade();
            page.is_some_and(|page| page.clip_key(path.into(), &event))
        });
    }
}

fn read_clips(core: &AppCore) -> Result<Vec<ClipSummary>, Localized> {
    core.recent_clips(RECENT_CLIPS)
        .inspect_err(|error| tracing::warn!(code = error.code, "latest clips can not be read"))
}

fn read_storage(core: &AppCore) -> Option<StorageStatus> {
    core.storage_status()
        .inspect_err(|error| tracing::warn!(code = error.code, "disk space can not be read"))
        .ok()
}

#[cfg(test)]
mod tests;

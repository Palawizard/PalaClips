use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::{Language, text};
use palaclips_app_core::view::audio::candidates::{
    Candidate, available, in_shown_order, running_processes,
};
use palaclips_app_core::view::audio::{
    DeviceChoice, EXCEPT_PALACLIPS, NameChoice, Row, desktop_choice, device_id, many_tracks_text,
    name_choice, recorded, renamed, rows, with_desktop_choice, with_new_app, with_offset,
    without_app,
};
use palaclips_app_core::view::levels::share_of_a_meter;
use palaclips_engine::EngineConfig;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::sources::{AppSession, AudioDevice};
use slint::{ComponentHandle, Global, SharedString, Timer};

use self::calibration::Panel;
pub use self::scene::icon_of;
use self::scene::{Scene, named};
use self::state::State;
use crate::app_icons::AppIcons;
use crate::draft::{Owner, PageDraft};
use crate::meters::LevelMeters;
use crate::rows::Rows;
use crate::ui::{Audio, AudioCandidate, AudioTrack, MainWindow, MenuRow};
use crate::wiring::after;
use crate::worker::Worker;
use crate::{desktop, menus, window};

mod calibration;
mod scene;
mod state;
mod system;
#[cfg(test)]
mod tests;

const LISTEN_EVERY: Duration = Duration::from_millis(100);
const LISTEN_EVERY_IN_BACKGROUND: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Models {
    tracks: Rows<AudioTrack>,
    outputs: Rows<MenuRow>,
    inputs: Rows<MenuRow>,
    candidates: Rows<AudioCandidate>,
    levels: Rows<f32>,
}

pub struct AudioPage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    icons: Rc<AppIcons>,
    meters: Rc<LevelMeters>,
    shown: Cell<bool>,
    rate: Cell<LevelRate>,
    // An answer to an older question is ignored: the page was left, or listens at another pace.
    listening: Cell<u64>,
    started: Instant,
    draft: PageDraft,
    state: RefCell<State>,
    calibration: Panel,
    models: Models,
    timer: Timer,
}

impl AudioPage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        long_worker: Worker,
        icons: &Rc<AppIcons>,
        meters: &Rc<LevelMeters>,
    ) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            icons: icons.clone(),
            meters: meters.clone(),
            shown: Cell::default(),
            rate: Cell::new(LevelRate::Focused),
            listening: Cell::default(),
            started: Instant::now(),
            draft: PageDraft::new(core, worker, Owner::Audio),
            state: RefCell::default(),
            calibration: Panel::new(long_worker),
            models: Models::default(),
            timer: Timer::default(),
        });
        page.connect();
        page.connect_calibration();
        page
    }

    pub fn draft(&self) -> &PageDraft {
        &self.draft
    }

    pub fn show(&self) {
        if self.shown.replace(true) {
            return;
        }
        self.state.take();
        self.move_the_focus(false);
        Audio::get(&self.ui).set_search(SharedString::default());
        self.list_devices();
        self.list_windows();
        self.listen();
        self.refresh();
    }

    pub fn hide(&self) {
        if self.shown.replace(false) {
            self.stop_listening();
        }
    }

    pub fn set_rate(&self, rate: LevelRate) {
        self.rate.set(rate);
        self.stop_listening();
        if !self.shown.get() || rate == LevelRate::Off {
            return;
        }
        if rate == LevelRate::Focused {
            self.list_windows();
        }
        self.listen();
    }

    pub fn receive(&self, event: &EngineEvent) {
        match event {
            EngineEvent::StateChanged { state } => self.draft.engine_state(*state),
            EngineEvent::AudioLevels { .. } | EngineEvent::PerformanceStats { .. } => {}
            _ => self.refresh(),
        }
    }

    pub fn refresh(&self) {
        if self.shown.get() {
            self.draw();
        }
    }

    fn connect(self: &Rc<Self>) {
        let shown = Audio::get(&self.ui);
        shown.set_tracks(self.models.tracks.model());
        shown.set_outputs(self.models.outputs.model());
        shown.set_inputs(self.models.inputs.model());
        shown.set_candidates(self.models.candidates.model());
        shown.set_candidate_levels(self.models.levels.model());
        let page = Rc::downgrade(self);
        macro_rules! on {
            ($connect:ident, |$page:ident $(, $argument:ident)*| $action:expr) => {{
                let page = page.clone();
                shown.$connect(move |$($argument),*| match page.upgrade() {
                    Some($page) => $action,
                    None => Default::default(),
                });
            }};
        }
        on!(on_set_recorded, |page, key, on| page
            .change_track(&key, |audio, row| recorded(
                audio, row.kind, on
            )));
        on!(on_set_offset, |page, key, ms| page
            .change_track(&key, |audio, row| with_offset(
                audio, row, ms
            )));
        on!(on_rename, |page, key, typed| page.rename(&key, &typed));
        on!(on_remove, |page, key| page.remove(&key));
        on!(on_set_desktop, |page, on| page
            .set(|audio| audio.desktop_in_full_mix = on));
        on!(on_pick_output, |page, index| page.pick_output(index));
        on!(on_pick_input, |page, index| page.pick_input(index));
        on!(on_set_gain, |page, gain| page
            .set(|audio| audio.microphone_gain_db = gain as f32));
        on!(on_set_microphone_in_mix, |page, on| page
            .set(|audio| audio.microphone_in_full_mix = on));
        on!(on_searched, |page| page.refresh());
        on!(on_add, |page, exe| page.add(&exe));
        on!(on_hold, |page, exe, holds| page.hold(&exe, holds));
        on!(on_apply, |page| page.end_draft(true));
        on!(on_discard, |page| page.end_draft(false));
    }

    fn list_devices(&self) {
        self.worker.run(
            |_| (system::devices(false), system::devices(true)),
            |answers| window::with_page(|page| page.audio().devices_listed(answers)),
        );
    }

    fn devices_listed(
        &self,
        (outputs, inputs): (
            Result<Vec<AudioDevice>, Localized>,
            Result<Vec<AudioDevice>, Localized>,
        ),
    ) {
        let mut state = self.state.borrow_mut();
        state.outputs = Some(read(outputs, "périphériques de sortie"));
        state.inputs = Some(read(inputs, "périphériques d'entrée"));
        drop(state);
        self.refresh();
    }

    fn list_windows(&self) {
        self.worker.run(
            |_| desktop::targets(),
            |answer| window::with_page(|page| page.audio().windows_listed(answer)),
        );
    }

    fn windows_listed(&self, answer: Result<Vec<TargetInfo>, Localized>) {
        self.state.borrow_mut().windows = Some(read(answer, "fenêtres"));
        self.refresh();
    }

    fn stop_listening(&self) {
        self.listening.set(self.listening.get() + 1);
        self.timer.stop();
    }

    fn listen(&self) {
        let asked = self.listening.get();
        self.worker.run(
            |_| system::sessions(),
            move |answer| window::with_page(|page| page.audio().answered(asked, answer)),
        );
    }

    fn answered(self: &Rc<Self>, asked: u64, answer: Result<Vec<AppSession>, Localized>) {
        if asked != self.listening.get() {
            return;
        }
        match answer {
            Ok(sessions) => self.heard(sessions),
            // Asked again right after: one line for the first failure is enough.
            Err(error) if self.state.borrow().sessions.is_none() => {
                self.heard(read(Err(error), "applis qui jouent un son"));
            }
            Err(_) => {}
        }
        let pause = match self.rate.get() {
            LevelRate::Focused => LISTEN_EVERY,
            LevelRate::Background | LevelRate::Off => LISTEN_EVERY_IN_BACKGROUND,
        };
        after(&Rc::downgrade(self), &self.timer, pause, |page| {
            page.listen();
        });
    }

    fn heard(&self, sessions: Vec<AppSession>) {
        let now_ms = self.now_ms();
        let changed = self.state.borrow_mut().hear(sessions, now_ms);
        if changed {
            self.refresh();
        } else {
            self.draw_levels();
        }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn change(&self, change: impl FnOnce(&AudioSettings) -> AudioSettings) {
        let mut config = self.draft.config();
        config.audio = change(&config.audio);
        self.draft.change(&config);
    }

    fn set(&self, set: impl FnOnce(&mut AudioSettings)) {
        self.change(|audio| {
            let mut next = audio.clone();
            set(&mut next);
            next
        });
    }

    fn row(&self, key: &str) -> Option<Row> {
        let rows = rows(&self.draft.config().audio);
        rows.into_iter().find(|row| row.key == key)
    }

    fn change_track(&self, key: &str, change: impl FnOnce(&AudioSettings, &Row) -> AudioSettings) {
        if let Some(row) = self.row(key) {
            self.change(|audio| change(audio, &row));
        }
    }

    fn rename(&self, key: &str, typed: &str) -> SharedString {
        let choice = name_choice(&rows(&self.draft.config().audio), key, typed);
        self.state.borrow_mut().refused_names.remove(key);
        match choice {
            NameChoice::Keep => self.refresh(),
            NameChoice::Taken(name) => {
                let mut state = self.state.borrow_mut();
                state.refused_names.insert(key.to_owned(), name);
                drop(state);
                self.refresh();
            }
            NameChoice::Rename(name) => {
                self.change_track(key, |audio, row| renamed(audio, row, &name));
            }
        }
        let name = self.row(key).map(|row| row.label);
        name.unwrap_or_else(|| typed.to_owned()).into()
    }

    fn remove(&self, key: &str) {
        let Some(exe) = self.row(key).and_then(|row| row.exe) else {
            return;
        };
        self.state.borrow_mut().refused_names.remove(key);
        self.change(|audio| without_app(audio, &exe));
        self.focus_the_tracks();
    }

    fn pick_output(&self, index: i32) {
        let audio = self.draft.config().audio;
        let (choices, _) = self.state.borrow().outputs(self.core.language(), &audio);
        if let Some(choice) = picked(&choices, index) {
            self.change(|audio| with_desktop_choice(audio, &choice.id));
        }
    }

    fn pick_input(&self, index: i32) {
        let audio = self.draft.config().audio;
        let (choices, _) = self.state.borrow().inputs(self.core.language(), &audio);
        if let Some(choice) = picked(&choices, index) {
            self.set(|audio| audio.microphone_device_id = device_id(&choice.id));
        }
    }

    fn add(&self, exe: &str) {
        let found = self
            .candidates()
            .into_iter()
            .find(|candidate| candidate.exe == exe);
        if let Some(Candidate { exe, name, .. }) = found {
            self.change(|audio| with_new_app(audio, &exe, &name));
            self.focus_the_tracks();
        }
    }

    // The list may move again at the next levels only: right now, the focus may just go to another of its lines.
    fn hold(&self, exe: &str, holds: bool) {
        let mut state = self.state.borrow_mut();
        if holds {
            state.held = Some(exe.to_owned());
        } else if state.held.as_deref() == Some(exe) {
            state.held = None;
        }
    }

    // The buttons leave with the bar: the focus goes back to the tracks.
    fn end_draft(&self, applies: bool) {
        if applies {
            self.draft.apply();
        } else {
            self.draft.cancel();
        }
        self.focus_the_tracks();
    }

    fn focus_the_tracks(&self) {
        let shown = Audio::get(&self.ui);
        shown.set_list_requests(shown.get_list_requests().wrapping_add(1));
    }

    fn candidates(&self) -> Vec<Candidate> {
        let state = self.state.borrow();
        let config = self.draft.config();
        let search = Audio::get(&self.ui).get_search();
        let open = state.open(&config);
        let fresh = available(&open, &config.audio, &search, &state.heard, self.now_ms());
        in_shown_order(fresh, &state.candidates, state.has_the_focus_in_the_list())
    }

    fn draw(&self) {
        let config = self.draft.config();
        let candidates = self.candidates();
        self.ask_icons(&config, &candidates);
        let state = self.state.borrow();
        let engine = self.core.status().unwrap_or_default();
        let scene = Scene {
            language: self.core.language(),
            config: &config,
            saved: &self.draft.saved(),
            armed: self.draft.armed(),
            calibrating: self.calibration.is_running(),
            engine: &engine,
            state: &state,
            icons: &self.icons,
        };
        self.meters.resize(scene.running().len());
        let tracks = scene.tracks();
        let others = candidates.iter().map(|found| scene.candidate(found));
        let others: Vec<AudioCandidate> = others.collect();
        drop(state);
        self.models
            .tracks
            .update(tracks, |track| track.key.clone(), AudioTrack::eq);
        self.state.borrow_mut().candidates =
            candidates.into_iter().map(|found| found.exe).collect();
        self.draw_levels();
        self.models
            .candidates
            .update(others, |found| found.exe.clone(), AudioCandidate::eq);
        self.draw_settings(&config.audio);
        self.draw_messages(&config.audio);
        self.draw_calibration(&config);
    }

    fn ask_icons(&self, config: &EngineConfig, candidates: &[Candidate]) {
        for candidate in candidates {
            self.icons.ask(&candidate.exe, candidate.process_id);
        }
        let launched = running_processes(&self.state.borrow().open(config));
        for track in &config.audio.app_tracks {
            if let Some(process_id) = launched.get(&track.exe_name.to_lowercase()) {
                self.icons.ask(&track.exe_name, *process_id);
            }
        }
    }

    fn draw_levels(&self) {
        let state = self.state.borrow();
        let levels = state
            .candidates
            .iter()
            .map(|exe| share_of_a_meter(state.level_of(exe)) as f32);
        self.models.levels.replace(levels.collect());
    }

    fn draw_settings(&self, audio: &AudioSettings) {
        let language = self.core.language();
        let shown = Audio::get(&self.ui);
        let mix = audio.full_mix_title();
        let said = |key: &str| named(language, key, mix).into();
        let rows_of = |choices: Vec<DeviceChoice>| {
            menus::choices(choices.into_iter().map(|choice| choice.label))
        };
        let (outputs, output) = self.state.borrow().outputs(language, audio);
        let (inputs, input) = self.state.borrow().inputs(language, audio);
        self.models.outputs.replace(rows_of(outputs));
        self.models.inputs.replace(rows_of(inputs));
        shown.set_output(output as i32);
        shown.set_input(input as i32);
        shown.set_desktop(audio.desktop_in_full_mix);
        shown.set_desktop_label(said("settings.audio.desktopLabel"));
        shown.set_desktop_source(said("settings.audio.desktopSource"));
        shown
            .set_own_sounds(audio.desktop_in_full_mix && desktop_choice(audio) != EXCEPT_PALACLIPS);
        shown.set_gain(audio.microphone_gain_db.round() as i32);
        shown.set_microphone_in_mix(audio.microphone_in_full_mix);
        shown.set_in_mix(said("settings.audio.inFullMix"));
        shown.set_in_mix_label(said("settings.audio.inFullMixLabel"));
    }

    fn draw_messages(&self, audio: &AudioSettings) {
        let language = self.core.language();
        let shown = Audio::get(&self.ui);
        let many = many_tracks_text(language, audio).unwrap_or_default();
        shown.set_many_tracks(many.into());
        shown.set_no_candidate(self.no_candidate(language, &shown.get_search()).into());
        let footer = self.draft.footer();
        shown.set_error(footer.error);
        shown.set_warning(footer.warning);
        shown.set_notice(footer.notice);
    }

    fn no_candidate(&self, language: Language, search: &str) -> String {
        let state = self.state.borrow();
        let listed = state.sessions.is_some() && state.windows.is_some();
        if !listed || !state.candidates.is_empty() {
            return String::new();
        }
        if search.trim().is_empty() {
            text(language, "settings.audio.noOther")
        } else {
            text(language, "settings.audio.noMatch")
        }
    }
}

fn picked(choices: &[DeviceChoice], index: i32) -> Option<&DeviceChoice> {
    choices.get(usize::try_from(index).ok()?)
}

// The page works without one of its lists: it is empty, and the log says why.
fn read<T>(answer: Result<Vec<T>, Localized>, what: &str) -> Vec<T> {
    answer.unwrap_or_else(|error| {
        tracing::warn!(%error, what, "liste de la page Audio illisible");
        Vec::new()
    })
}

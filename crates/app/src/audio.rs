use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::view::audio::candidates::{Candidate, running_processes};
use palaclips_app_core::view::audio::state::AudioState;
use palaclips_app_core::view::audio::texts::{choose_game_label, many_tracks_text, mix_texts};
use palaclips_app_core::view::audio::{
    NameChoice, Row, desktop_choice, device_id, microphone_choice, name_choice, recorded,
    records_own_sounds, renamed, rows, with_desktop_choice, with_offset, without_app,
};
use palaclips_app_core::view::destination::{Destination, View};
use palaclips_app_core::view::levels::share_of_a_meter;
use palaclips_app_core::view::settings::restarts::title_key;
use palaclips_engine::EngineConfig;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::sources::{AppSession, AudioDevice};
use slint::{ComponentHandle, Global, SharedString, Timer};

use self::calibration::Panel;
use self::scene::Scene;
use crate::app_browser::AppBrowser;
use crate::app_icons::AppIcons;
use crate::draft::{Owner, PageDraft};
use crate::menus::Choices;
use crate::meters::LevelMeters;
use crate::rows::Rows;
use crate::ui::{Audio, AudioCandidate, AudioTrack, MainWindow};
use crate::wiring::{after, on};
use crate::worker::{Worker, noted};
use crate::{desktop, window};

mod apps;
mod calibration;
mod scene;
pub(crate) mod system;
#[cfg(test)]
mod tests;

const LISTEN_EVERY: Duration = Duration::from_millis(100);
const LISTEN_EVERY_IN_BACKGROUND: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Models {
    tracks: Rows<AudioTrack>,
    outputs: Choices<String>,
    inputs: Choices<String>,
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
    state: RefCell<AudioState>,
    calibration: Panel,
    browser: Rc<AppBrowser>,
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
            browser: AppBrowser::new(ui, core, worker, |page, answer| {
                page.audio().picked(page, answer);
            }),
            models: Models::default(),
            timer: Timer::default(),
        });
        let title = title_key(&Destination::page(View::Audio));
        Audio::get(ui).set_restarts(title.into());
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
        self.draft.forget_the_messages();
        self.calibration.resume(&self.core);
        self.move_the_focus(false);
        Audio::get(&self.ui).set_search(SharedString::default());
        self.list_devices();
        self.look_for_a_virtual_chain();
        self.list_windows();
        self.listen();
        self.refresh();
    }

    pub fn hide(&self) {
        if self.shown.replace(false) {
            self.stop_listening();
        }
    }

    pub fn take_unread_refusal(&self) -> Option<Localized> {
        self.state.borrow_mut().take_unread_refusal(self.now_ms())
    }

    pub fn close(&self) {
        if let Some(refused) = self.take_unread_refusal() {
            window::tell(vec![refused]);
        }
    }

    pub fn set_rate(&self, rate: LevelRate) {
        self.rate.set(rate);
        self.stop_listening();
        if !self.shown.get() || rate == LevelRate::Off {
            return;
        }
        if rate == LevelRate::Focused {
            self.list_devices();
            self.look_for_a_virtual_chain();
            self.list_windows();
        }
        self.listen();
    }

    pub fn receive(&self, event: &EngineEvent) {
        match event {
            EngineEvent::StateChanged { .. }
            | EngineEvent::AudioLevels { .. }
            | EngineEvent::PerformanceStats { .. } => {}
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
        on!(shown, page, on_set_recorded, |page, key, on| page
            .change_track(&key, |audio, row| recorded(
                audio, row.kind, on
            )));
        on!(shown, page, on_set_offset, |page, key, ms| page
            .change_track(&key, |audio, row| with_offset(
                audio, row, ms
            )));
        on!(shown, page, on_tune, |page, key| page.tune(&key));
        on!(shown, page, on_rename, |page, key, typed| page
            .rename(&key, &typed));
        on!(shown, page, on_name_edited, |page, key| page
            .name_edited(&key));
        on!(shown, page, on_remove, |page, key| page.remove(&key));
        on!(shown, page, on_set_desktop, |page, on| page
            .set(|audio| audio.desktop_in_full_mix = on));
        on!(shown, page, on_pick_output, |page, index| page
            .pick_output(index));
        on!(shown, page, on_pick_input, |page, index| page
            .pick_input(index));
        on!(shown, page, on_set_gain, |page, gain| page
            .set(|audio| audio.microphone_gain_db = gain as f32));
        on!(shown, page, on_set_microphone_in_mix, |page, on| page
            .set(|audio| audio.microphone_in_full_mix = on));
        on!(shown, page, on_searched, |page| page.refresh());
        on!(shown, page, on_add, |page, exe| page.add(&exe));
        on!(shown, page, on_browse, |page| page.browse());
        on!(shown, page, on_choose_game_app, |page| page
            .choose_game_app());
        on!(shown, page, on_leave_game_choice, |page| page
            .leave_game_choice());
        on!(shown, page, on_follow_the_game, |page| page
            .follow_for_the_game(None));
        on!(shown, page, on_hold, |page, exe, holds| page
            .hold(&exe, holds));
    }

    fn list_devices(&self) {
        self.worker.run(
            |_| {
                let outputs = noted(system::devices(false), "output devices");
                let inputs = noted(system::devices(true), "input devices");
                (outputs, inputs)
            },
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
        state.outputs.answered(outputs);
        state.inputs.answered(inputs);
        drop(state);
        self.refresh();
    }

    fn look_for_a_virtual_chain(&self) {
        self.worker.run(
            |_| noted(system::running_programs(), "programs"),
            |answer| {
                window::with_page(|page| {
                    page.audio().calibration.programs_listed(page.ui(), answer)
                });
            },
        );
    }

    fn list_windows(&self) {
        self.worker.run(
            |_| noted(desktop::targets(), "windows"),
            |answer| window::with_page(|page| page.audio().windows_listed(answer)),
        );
    }

    fn windows_listed(&self, answer: Result<Vec<TargetInfo>, Localized>) {
        self.state.borrow_mut().apps.windows.answered(answer);
        self.refresh();
    }

    fn stop_listening(&self) {
        self.listening.set(self.listening.get() + 1);
        self.timer.stop();
    }

    fn listen(&self) {
        let asked = self.listening.get();
        self.worker.run(
            |_| desktop::sessions(),
            move |answer| window::with_page(|page| page.audio().answered(asked, answer)),
        );
    }

    fn answered(self: &Rc<Self>, asked: u64, answer: Result<Vec<AppSession>, Localized>) {
        if asked != self.listening.get() {
            return;
        }
        // Asked again right after: one line for the first failure is enough.
        let failed_before = self.state.borrow().apps.sessions.error().is_some();
        self.heard(if failed_before {
            answer
        } else {
            noted(answer, "apps playing sound")
        });
        let pause = match self.rate.get() {
            LevelRate::Focused => LISTEN_EVERY,
            LevelRate::Background | LevelRate::Off => LISTEN_EVERY_IN_BACKGROUND,
        };
        after(&Rc::downgrade(self), &self.timer, pause, |page| {
            page.listen();
        });
    }

    fn heard(&self, answer: Result<Vec<AppSession>, Localized>) {
        let now_ms = self.now_ms();
        let changed = self.state.borrow_mut().hear(answer, now_ms);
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

    fn tune(&self, key: &str) {
        self.state.borrow_mut().unfold_or_fold(key);
        self.refresh();
    }

    fn rename(&self, key: &str, typed: &str) -> SharedString {
        let choice = name_choice(&rows(&self.draft.config().audio), key, typed);
        match choice {
            NameChoice::Keep => self.refresh(),
            NameChoice::Taken(name) => {
                let now_ms = self.now_ms();
                let mut state = self.state.borrow_mut();
                state.refused_names.refuse(key, name, now_ms);
                drop(state);
                self.refresh();
            }
            NameChoice::Rename(name) => {
                self.state.borrow_mut().refused_names.forget(key);
                self.change_track(key, |audio, row| renamed(audio, row, &name));
            }
        }
        let name = self.row(key).map(|row| row.label);
        name.unwrap_or_else(|| typed.to_owned()).into()
    }

    fn name_edited(&self, key: &str) {
        let was_refused = self.state.borrow_mut().refused_names.forget(key);
        if was_refused {
            self.refresh();
        }
    }

    fn remove(&self, key: &str) {
        let Some(exe) = self.row(key).and_then(|row| row.exe) else {
            return;
        };
        self.state.borrow_mut().refusal = None;
        self.change(|audio| without_app(audio, &exe));
        self.focus_the_tracks();
    }

    fn pick_output(&self, index: i32) {
        if let Some(id) = self.models.outputs.at(index) {
            self.change(|audio| with_desktop_choice(audio, &id));
        }
    }

    fn pick_input(&self, index: i32) {
        if let Some(id) = self.models.inputs.at(index) {
            self.set(|audio| audio.microphone_device_id = device_id(&id));
        }
    }

    // The buttons leave with the bar: the focus goes back to the tracks.
    pub fn draft_ended(&self) {
        self.leave_game_choice();
    }

    fn focus_the_tracks(&self) {
        let shown = Audio::get(&self.ui);
        shown.set_list_requests(shown.get_list_requests().wrapping_add(1));
    }

    fn draw(&self) {
        let config = self.draft.config();
        let names = rows(&config.audio);
        self.state.borrow_mut().forget_the_free_names(&names);
        let candidates = self.candidates();
        self.ask_icons(&config, &candidates);
        let state = self.state.borrow();
        let engine = self.core.status().unwrap_or_default();
        let scene = Scene {
            language: self.core.language(),
            config: &config,
            saved: &self.draft.saved(),
            captured: &self.core.captured_config(),
            armed: self.draft.armed(),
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
        let texts = mix_texts(language, audio);
        let (outputs, inputs) = (&self.models.outputs, &self.models.inputs);
        outputs.offer(self.state.borrow().outputs(language, audio));
        inputs.offer(self.state.borrow().inputs(language, audio));
        shown.set_output(outputs.place(desktop_choice(audio)));
        shown.set_input(inputs.place(microphone_choice(audio)));
        shown.set_desktop(audio.desktop_in_full_mix);
        shown.set_desktop_label(texts.desktop_label.into());
        shown.set_desktop_source(texts.desktop_source.into());
        shown.set_own_sounds(records_own_sounds(audio));
        shown.set_gain(audio.microphone_gain_db.round() as i32);
        shown.set_microphone_in_mix(audio.microphone_in_full_mix);
        shown.set_in_mix(texts.holds_the_microphone.into());
        shown.set_in_mix_label(texts.microphone_label.into());
        shown.set_game_fixed(audio.game_exe.is_some());
        shown.set_choosing_game(self.state.borrow().choosing_game);
        shown.set_choose_game_label(choose_game_label(language, audio).into());
    }

    fn draw_messages(&self, audio: &AudioSettings) {
        let language = self.core.language();
        let shown = Audio::get(&self.ui);
        let many = many_tracks_text(language, audio).unwrap_or_default();
        shown.set_many_tracks(many.into());
        let devices_error = self.state.borrow().devices_error(language);
        shown.set_devices_error(devices_error.into());
        self.draw_messages_of_the_apps(language);
        self.draft.draw_footer(&self.ui);
    }
}

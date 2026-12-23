use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::actions::Action;
use palaclips_app_core::hotkeys::HotkeyAction;
use palaclips_app_core::status::AppStatus;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::onboarding::summary::Shortcut;
use palaclips_app_core::view::onboarding::trial::{
    Next, SAVE_FAILURES, Stage, TestClip, is_left_out, stage, told,
};
use palaclips_app_core::view::settings::hotkeys::Saved;
use palaclips_app_core::view::status::{PendingActions, ReplayPhase};
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::library::ClipSummary;
use slint::{ComponentHandle, Global};

use crate::pictures::{Holder, Pictures, Thumbnail};
use crate::rows::Rows;
use crate::status::scene::{Scene, same_card};
use crate::ui::{ClipCard, HintWord, MainWindow, Onboarding};
use crate::window;
use crate::worker::{Worker, noted};

// The clip that was just saved is among the last ones.
const LAST_CLIPS: usize = 12;

#[derive(Default)]
struct State {
    on: bool,
    asked: bool,
    pending: PendingActions,
    // The last alert raised before the save that is under way.
    since: u64,
    // Asked for with the button, and not answered yet.
    saving: bool,
    // Where the clip is, then what the library says of it.
    path: Option<String>,
    clip: Option<ClipSummary>,
    unreadable: bool,
    error: Option<Localized>,
}

impl State {
    fn test_clip(&self, status: &AppStatus) -> TestClip {
        match (&self.path, &self.clip) {
            (None, _) => TestClip::None,
            // Its file may be read all the same.
            (Some(path), _) if is_left_out(status, self.since, path) => TestClip::Unlisted,
            (Some(_), None) if !self.unreadable => TestClip::Written,
            (Some(_), _) => TestClip::Shown,
        }
    }
}

pub struct Trial {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    pictures: Rc<Pictures>,
    state: RefCell<State>,
    words: Rows<HintWord>,
    clips: Rows<ClipCard>,
}

impl Trial {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        pictures: &Rc<Pictures>,
    ) -> Rc<Self> {
        let trial = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            pictures: pictures.clone(),
            state: RefCell::default(),
            words: Rows::default(),
            clips: Rows::default(),
        });
        let shown = Onboarding::get(ui);
        shown.set_trial_words(trial.words.model());
        shown.set_trial_clip(trial.clips.model());
        trial
    }

    pub fn begin(&self) {
        *self.state.borrow_mut() = State {
            on: true,
            since: self.status().raised,
            ..State::default()
        };
        // What stopped the replay may have been settled since.
        if matches!(self.phase(), ReplayPhase::Idle | ReplayPhase::Error) {
            self.arm();
        }
    }

    pub fn end(&self) {
        if std::mem::take(&mut *self.state.borrow_mut()).on {
            self.pictures.leave(Holder::Onboarding);
        }
    }

    fn status(&self) -> AppStatus {
        self.core.status().unwrap_or_default()
    }

    fn phase(&self) -> ReplayPhase {
        self.state.borrow().pending.phase(&self.status())
    }

    fn arm_if_idle(&self) {
        let waits = {
            let state = self.state.borrow();
            state.on && !state.asked && state.path.is_none()
        };
        if waits && self.phase() == ReplayPhase::Idle {
            self.arm();
        }
    }

    fn arm(&self) {
        self.state.borrow_mut().asked = true;
        self.run(Action::Arm);
    }

    fn run(&self, action: Action) {
        let done = self.core.run(action);
        let mut state = self.state.borrow_mut();
        match &done {
            Ok(()) => state.pending.started(action),
            Err(_) => state.pending.refused(),
        }
        state.error = done.err().map(|error| error.localized());
    }

    fn save(&self) {
        self.state.borrow_mut().since = self.status().raised;
        self.run(Action::Save);
        let mut state = self.state.borrow_mut();
        state.saving = state.error.is_none();
    }

    fn start_over(&self) {
        let mut state = self.state.borrow_mut();
        state.since = self.status().raised;
        state.path = None;
        state.clip = None;
        state.error = None;
    }

    fn stage(&self) -> Stage {
        let status = self.status();
        let state = self.state.borrow();
        let phase = state.pending.phase(&status);
        let clip = state.test_clip(&status);
        stage(phase, state.asked, status.buffered_secs, clip)
    }

    // Whether the clip is asked for in the gallery.
    pub fn go_on(&self) -> bool {
        match self.stage().next() {
            Next::Save => self.save(),
            Next::Retry => self.arm(),
            Next::Again => self.start_over(),
            Next::Gallery => return true,
        }
        self.draw();
        false
    }

    pub fn receive(&self, event: &EngineEvent) {
        if !self.state.borrow().on || matches!(event, EngineEvent::AudioLevels { .. }) {
            return;
        }
        self.state.borrow_mut().pending.apply(event);
        match event {
            EngineEvent::ClipSaved { path, .. } => {
                {
                    let mut state = self.state.borrow_mut();
                    state.path = Some(path.clone());
                    state.clip = None;
                    state.unreadable = false;
                    state.saving = false;
                    state.error = None;
                }
                self.read_the_clip();
            }
            EngineEvent::Alert { text, .. } if SAVE_FAILURES.contains(&text.code) => {
                self.state.borrow_mut().saving = false;
            }
            EngineEvent::StateChanged { .. } => self.state.borrow_mut().saving = false,
            _ => {}
        }
        self.arm_if_idle();
        self.draw();
    }

    // The thumbnail and the tracks may come after the clip.
    pub fn library_changed(&self) {
        let state = self.state.borrow();
        let awaited = state.on && state.path.is_some();
        drop(state);
        if awaited {
            self.read_the_clip();
        }
    }

    fn read_the_clip(&self) {
        self.worker.run(
            |core| noted(core.recent_clips(LAST_CLIPS), "clip d'essai"),
            |clips| window::with_page(|page| page.onboarding().trial().clips_read(clips)),
        );
    }

    pub(super) fn clips_read(&self, clips: Result<Vec<ClipSummary>, Localized>) {
        {
            let mut state = self.state.borrow_mut();
            let Some(path) = state.path.clone() else {
                return;
            };
            match clips {
                Ok(clips) => {
                    let found = clips.into_iter().find(|clip| clip.path == path);
                    state.clip = found.or_else(|| state.clip.take());
                    state.unreadable = false;
                    state.error = None;
                }
                Err(error) => {
                    state.unreadable = true;
                    state.error = Some(error);
                }
            }
            if let Some(clip) = &state.clip {
                self.pictures
                    .show(Holder::Onboarding, &[Thumbnail::from(clip)]);
            }
        }
        self.draw();
    }

    pub fn draw(&self) {
        if !self.state.borrow().on {
            return;
        }
        let language = self.core.language();
        let status = self.status();
        let saved = Saved::read(&self.core);
        let shortcut = Shortcut {
            keys: &saved.keys(language, HotkeyAction::SaveReplay),
            taken: saved.unavailable.contains(&HotkeyAction::SaveReplay),
        };
        let stage = self.stage();
        let state = self.state.borrow();
        let told = told(language, stage, (&status, state.since), shortcut);
        let scene = Scene {
            language,
            status: &status,
            config: &self.core.config(),
            phase: state.pending.phase(&status),
        };
        let there = state.clip.as_ref().filter(|_| stage == Stage::Saved);
        let clips = there.map_or(&[][..], std::slice::from_ref);
        let cards = scene.clips(clips, &self.pictures, None, &Calendar::now(language));
        self.clips
            .update(cards, |card| card.path.clone(), same_card);
        let words = told.words.into_iter().map(Into::into).collect();
        self.words.replace(words);
        let error = state.error.as_ref().map(|error| message(language, error));
        let shown = Onboarding::get(&self.ui);
        shown.set_trial_said(told.said.into());
        shown.set_trial_progress(told.progress.into());
        shown.set_trial_failure(told.failure.into());
        shown.set_trial_error(error.unwrap_or_default().into());
        shown.set_trial_next(stage.next().label(language).into());
        shown.set_trial_busy(stage.is_busy(state.saving));
        shown.set_trial_done(stage.is_done());
    }
}

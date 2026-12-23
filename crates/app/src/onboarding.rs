use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use palaclips_app_core::AppCore;
use palaclips_app_core::checks::FirstLaunchChecks;
use palaclips_app_core::hotkeys::HotkeyAction;
use palaclips_app_core::view::audio::device_id;
use palaclips_app_core::view::destination::{Destination, View};
use palaclips_app_core::view::format::UNKNOWN;
use palaclips_app_core::view::last_list::LastList;
use palaclips_app_core::view::onboarding::checks::Checks;
use palaclips_app_core::view::onboarding::choices::{
    Answer, Choice, DEFAULT_SAVE_KEYS, default_keys_taken, neighbour,
};
use palaclips_app_core::view::onboarding::{Journey, Question, Step};
use palaclips_app_core::view::settings::quality::encoders::{Encoders, Reading};
use palaclips_app_core::view::settings::quality::source_height;
use palaclips_engine::EngineConfig;
use palaclips_engine::encode::EncoderInfo;
use palaclips_engine::events::{EngineEvent, Localized};
use palaclips_engine::sources::AudioDevice;
use slint::language::KeyEvent;
use slint::{ComponentHandle, Global, Timer};

use crate::audio::system::devices;
use crate::capture::CapturePage;
use crate::draft::{Owner, PageDraft};
use crate::estimates::{Estimates, Measured, changes_the_source, measure};
use crate::keys::arrow;
use crate::menus::Choices;
use crate::pictures::Pictures;
use crate::rows::Rows;
use crate::settings::SettingsPage;
use crate::ui::{AnswerRow, CheckLine, MainWindow, Motion, Onboarding, SummaryLine};
use crate::wiring::{after, handler, on};
use crate::worker::{Worker, noted};
use crate::{dialogs, window};
use drawing::asks_more;
use trial::Trial;

mod drawing;
#[cfg(test)]
mod tests;
mod trial;

const OWNER: Owner = Owner::Onboarding;
// The picked card is seen lit before its question leaves.
const PICKED: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Picked {
    card: usize,
    // The save to wait for before going on.
    save: Option<u64>,
}

#[derive(Default)]
struct State {
    open: bool,
    journey: Journey,
    checks: Option<Result<FirstLaunchChecks, Localized>>,
    encoders: Encoders,
    inputs: LastList<AudioDevice>,
    estimates: Estimates,
    choices: Vec<Choice>,
    picked: Option<Picked>,
    // The card that asks for a detail before the next question.
    detailed: Option<usize>,
    // The shortcut in place when the advised one was refused.
    refused_over: Option<Option<String>>,
    picking: bool,
    folder_refused: bool,
    // Said once: the next time it is left all the same, and comes back at the next launch.
    end_refused: bool,
}

#[derive(Default)]
struct Models {
    checks: Rows<CheckLine>,
    answers: Rows<AnswerRow>,
    devices: Choices<String>,
    summary: Rows<SummaryLine>,
}

pub struct OnboardingPage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    capture: Rc<CapturePage>,
    settings: Rc<SettingsPage>,
    draft: PageDraft,
    state: RefCell<State>,
    trial: Rc<Trial>,
    models: Models,
    next: Timer,
}

impl OnboardingPage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        pictures: &Rc<Pictures>,
        (capture, settings): (&Rc<CapturePage>, &Rc<SettingsPage>),
    ) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            capture: capture.clone(),
            settings: settings.clone(),
            draft: PageDraft::new(core, worker, OWNER),
            state: RefCell::default(),
            trial: Trial::new(ui, core, worker, pictures),
            models: Models::default(),
            next: Timer::default(),
        });
        page.state.borrow_mut().open = core.onboarding_needed();
        page.connect();
        page
    }

    pub fn is_open(&self) -> bool {
        self.state.borrow().open
    }

    pub fn draft(&self) -> &PageDraft {
        &self.draft
    }

    pub fn trial(&self) -> &Rc<Trial> {
        &self.trial
    }

    fn connect(self: &Rc<Self>) {
        let shown = Onboarding::get(&self.ui);
        shown.set_open(self.is_open());
        shown.set_checks(self.models.checks.model());
        shown.set_answers(self.models.answers.model());
        shown.set_devices(self.models.devices.model());
        shown.set_summary(self.models.summary.model());
        shown.on_skip(handler(self, |page| page.finish(View::Status)));
        shown.on_go_back(handler(self, Self::go_back));
        shown.on_go_forward(handler(self, Self::go_forward));
        shown.on_go_aside(handler(self, |page| page.finish(View::Capture)));
        shown.on_open_clip(handler(self, |page| page.finish(View::Gallery)));
        shown.on_try_next(handler(self, |page| {
            if page.trial.go_on() {
                page.finish(View::Gallery);
            }
        }));
        let page = Rc::downgrade(self);
        on!(shown, page, on_pick, |page, card| page.pick(card as usize));
        on!(shown, page, on_move, |page, card, event| page
            .step(card as usize, &event));
        on!(shown, page, on_choose_device, |page, index| page
            .choose_device(index));
        on!(shown, page, on_edit, |page, line| page.edit(line as usize));
    }

    pub fn start(&self) {
        if !self.is_open() {
            return;
        }
        self.worker.run(
            |core| {
                let checks = noted(core.first_launch_checks(), OWNER.id());
                let encoders = noted(core.encoders(), OWNER.id());
                ((checks, encoders), noted(devices(true), OWNER.id()))
            },
            |((checks, encoders), inputs)| {
                window::with_page(|page| page.onboarding().read(checks, encoders, inputs));
            },
        );
        self.refresh();
    }

    fn read(
        &self,
        checks: Result<FirstLaunchChecks, Localized>,
        encoders: Result<Vec<EncoderInfo>, Localized>,
        inputs: Result<Vec<AudioDevice>, Localized>,
    ) {
        if !self.is_open() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            let folder = checks.as_ref().map(|checks| &checks.clips_dir_problem);
            state.folder_refused = !matches!(folder, Ok(None));
            state.checks = Some(checks);
            state.encoders.answered(encoders);
            state.inputs.answered(inputs);
        }
        let clips_dir = self.clips_dir();
        let trouble = self.with_checks(&clips_dir, |checks| checks.trouble());
        if let Some(trouble) = trouble {
            self.state.borrow_mut().journey.checked(trouble);
            self.arrive();
        }
    }

    fn with_checks<T>(&self, clips_dir: &str, ask: impl FnOnce(&Checks<'_>) -> T) -> T {
        let state = self.state.borrow();
        ask(&Checks {
            language: self.core.language(),
            answer: state.checks.as_ref(),
            encoders: &state.encoders,
            clips_dir,
        })
    }

    fn clips_dir(&self) -> String {
        let root = self.core.clips_root();
        root.map_or_else(|_| UNKNOWN.to_owned(), |root| root.display().to_string())
    }

    fn step_shown(&self) -> Step {
        self.state.borrow().journey.step()
    }

    // A new screen: what the last one left open is over.
    fn arrive(&self) {
        self.next.stop();
        self.settings.hotkeys().give_up();
        {
            let mut state = self.state.borrow_mut();
            state.picked = None;
            state.detailed = None;
            state.refused_over = None;
        }
        self.draft.forget_the_messages();
        let step = self.step_shown();
        if step == Step::Question(Question::Screen) {
            self.capture.show_the_screens();
        } else {
            self.capture.hide();
        }
        if step == Step::Trial {
            self.trial.begin();
        } else {
            self.trial.end();
        }
        self.refresh();
        let shown = Onboarding::get(&self.ui);
        shown.set_arrivals(shown.get_arrivals().wrapping_add(1));
    }

    fn advance(&self) {
        let config = self.draft.config();
        self.state.borrow_mut().journey.advance(&config);
        Onboarding::get(&self.ui).set_backward(false);
        self.arrive();
    }

    fn go_back(self: &Rc<Self>) {
        let config = self.draft.config();
        let went = self.state.borrow_mut().journey.back(&config);
        if went {
            Onboarding::get(&self.ui).set_backward(true);
            self.arrive();
        }
    }

    fn edit(&self, line: usize) {
        let asked = palaclips_app_core::view::onboarding::questions(&self.draft.config());
        if let Some(question) = asked.get(line) {
            self.state.borrow_mut().journey.edit(*question);
            Onboarding::get(&self.ui).set_backward(false);
            self.arrive();
        }
    }

    fn go_forward(self: &Rc<Self>) {
        match self.step_shown() {
            Step::Trial => self.finish(View::Status),
            Step::Checks => {
                self.lower_for_the_processor();
                self.advance();
            }
            _ => self.advance(),
        }
    }

    // A game cannot spare what a full quality takes from the processor.
    fn lower_for_the_processor(&self) {
        let mut config = self.draft.config();
        {
            let mut state = self.state.borrow_mut();
            let reading = state.encoders.reading(self.core.language());
            if !matches!(reading, Reading::Processor(_)) {
                return;
            }
            let height = source_height(state.estimates.replay.as_ref());
            let encoder = config.video.encoder;
            state.encoders.choose(&mut config, encoder, height);
        }
        self.draft.commit(&config, |_| {});
    }

    fn step(&self, card: usize, event: &KeyEvent) -> bool {
        let Some(step) = arrow(event) else {
            return false;
        };
        let cards = self.models.answers.len();
        let shown = Onboarding::get(&self.ui);
        shown.set_wanted(neighbour(cards, card, step) as i32);
        shown.set_moves(shown.get_moves().wrapping_add(1));
        true
    }

    fn pick(self: &Rc<Self>, card: usize) {
        let answer = {
            let state = self.state.borrow();
            if state.picked.is_some() || state.picking {
                return;
            }
            state.choices.get(card).map(|choice| choice.answer)
        };
        let Some(answer) = answer else {
            return;
        };
        self.settings.hotkeys().give_up();
        self.draft.forget_the_messages();
        self.state.borrow_mut().detailed = None;
        match answer {
            Answer::KeepFolder => self.try_folder(card, None),
            Answer::PickFolder => self.pick_folder(card),
            Answer::DefaultKeys => self.take_the_default_keys(card),
            Answer::OtherKeys => self.ask_for_keys(card),
            _ if asks_more(answer, self.state.borrow().inputs.items().len() > 1) => {
                self.state.borrow_mut().detailed = Some(card);
                self.keep(answer);
            }
            _ => {
                let save = self.keep(answer);
                self.light(card, save);
            }
        }
        self.refresh();
    }

    fn keep(&self, answer: Answer) -> Option<u64> {
        let next = answer.over(&self.draft.config())?;
        self.draft.commit(&next, |_| {})
    }

    fn light(self: &Rc<Self>, card: usize, save: Option<u64>) {
        self.state.borrow_mut().picked = Some(Picked { card, save });
        if save.is_none() {
            self.leave_soon();
        }
    }

    fn leave_soon(self: &Rc<Self>) {
        let allowed = Motion::get(&self.ui).get_allowed();
        let pause = if allowed { PICKED } else { Duration::ZERO };
        after(&Rc::downgrade(self), &self.next, pause, |page| {
            page.advance();
        });
    }

    // A refused answer keeps its question: the reason is under it.
    pub fn saved(self: &Rc<Self>, number: u64, well: bool) {
        if !well {
            self.close_a_refused_detail();
        }
        let awaited = self.state.borrow().picked.and_then(|picked| picked.save);
        if awaited != Some(number) {
            return;
        }
        if well {
            self.leave_soon();
        } else {
            self.state.borrow_mut().picked = None;
            self.refresh();
        }
    }

    // The list of microphones is there before the engine agrees to record one.
    fn close_a_refused_detail(&self) {
        let microphone = self.step_shown() == Step::Question(Question::Microphone);
        if microphone && !self.draft.config().audio.record_microphone {
            self.state.borrow_mut().detailed = None;
            self.refresh();
        }
    }

    fn pick_folder(self: &Rc<Self>, card: usize) {
        self.state.borrow_mut().picking = true;
        let page = Rc::downgrade(self);
        let asked = dialogs::pick_folder(
            self.ui.window(),
            self.core.language(),
            self.core.clips_root().ok().as_deref(),
            move |folder| {
                if let Some(page) = page.upgrade() {
                    page.folder_picked(card, folder);
                }
            },
        );
        if let Err(error) = asked {
            self.state.borrow_mut().picking = false;
            self.draft.fail(None, error);
        }
    }

    fn folder_picked(self: &Rc<Self>, card: usize, folder: Option<PathBuf>) {
        self.state.borrow_mut().picking = false;
        // The question may have been left while the box was open.
        if !self.is_open() || self.step_shown() != Step::Question(Question::Folder) {
            return;
        }
        if folder.is_some() {
            self.try_folder(card, folder);
        }
        self.refresh();
    }

    // Otherwise the first clip would be the one to find out.
    fn try_folder(&self, card: usize, folder: Option<PathBuf>) {
        self.state.borrow_mut().picked = Some(Picked { card, save: None });
        self.worker.run(
            move |core| {
                let answer = core.check_clips_dir(folder.as_deref());
                (folder, noted(answer, OWNER.id()))
            },
            move |(folder, answer)| {
                window::with_page(|page| page.onboarding().folder_tried(card, folder, answer));
            },
        );
    }

    fn folder_tried(
        self: &Rc<Self>,
        card: usize,
        folder: Option<PathBuf>,
        answer: Result<(), Localized>,
    ) {
        let waits = self.state.borrow().picked.map(|picked| picked.card) == Some(card);
        // The question may have been left before the disk answered.
        if !waits || self.step_shown() != Step::Question(Question::Folder) {
            return;
        }
        match answer {
            Ok(()) => {
                self.state.borrow_mut().folder_refused = false;
                let save = folder.and_then(|folder| {
                    let mut config = self.draft.config();
                    config.storage.clips_dir = Some(folder);
                    self.draft.commit(&config, |_| {})
                });
                self.light(card, save);
            }
            Err(error) => {
                {
                    let mut state = self.state.borrow_mut();
                    state.picked = None;
                    state.folder_refused |= folder.is_none();
                }
                self.draft.fail(None, error);
            }
        }
        self.refresh();
    }

    fn take_the_default_keys(self: &Rc<Self>, card: usize) {
        let before = self.core.hotkeys();
        let kept = before.save_replay.clone();
        let works = !self
            .core
            .unavailable_hotkeys()
            .contains(&HotkeyAction::SaveReplay);
        if works && kept.as_deref() == Some(DEFAULT_SAVE_KEYS) {
            return self.light(card, None);
        }
        let wanted = before.with(HotkeyAction::SaveReplay, Some(DEFAULT_SAVE_KEYS.to_owned()));
        match noted(self.core.set_hotkeys(&wanted), OWNER.id()) {
            Ok(()) => self.light(card, None),
            Err(error) if default_keys_taken(&error) => {
                let choices = self.state.borrow().choices.clone();
                let other = choices
                    .iter()
                    .position(|one| one.answer == Answer::OtherKeys);
                self.ask_for_keys(other.unwrap_or(card));
                self.state.borrow_mut().refused_over = Some(kept);
            }
            Err(error) => self.draft.fail(None, error),
        }
    }

    fn ask_for_keys(&self, card: usize) {
        self.settings.hotkeys().open();
        self.state.borrow_mut().detailed = Some(card);
    }

    fn choose_device(&self, index: i32) {
        if let Some(id) = self.models.devices.at(index) {
            let mut config = self.draft.config();
            config.audio.microphone_device_id = device_id(&id);
            self.draft.commit(&config, |_| {});
        }
    }

    fn finish(&self, view: View) {
        if let Err(error) = noted(self.core.finish_onboarding(), OWNER.id())
            && !std::mem::replace(&mut self.state.borrow_mut().end_refused, true)
        {
            self.draft.fail(None, error);
            return;
        }
        self.next.stop();
        self.settings.hotkeys().give_up();
        self.capture.hide();
        self.trial.end();
        {
            let mut state = self.state.borrow_mut();
            state.open = false;
            state.picked = None;
        }
        Onboarding::get(&self.ui).set_open(false);
        window::with_page(|page| page.leave_the_onboarding(&Destination::page(view)));
    }

    pub fn receive(&self, event: &EngineEvent) {
        if !self.is_open() {
            return;
        }
        if changes_the_source(event) {
            self.state.borrow_mut().estimates.forget();
            self.refresh();
        }
        self.trial.receive(event);
    }

    fn estimate(&self, config: &EngineConfig) {
        if self.state.borrow_mut().estimates.ask(config) {
            let config = config.clone();
            self.worker.run(
                move |_| measure(&config),
                |measured| window::with_page(|page| page.onboarding().estimated(measured)),
            );
        }
    }

    fn estimated(&self, measured: Measured) {
        self.state.borrow_mut().estimates.answered(measured);
        self.refresh();
    }
}

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::config_draft::{ConfigDraft, Save, restart_key};
use palaclips_app_core::view::destination::{Section, View};
use palaclips_app_core::view::leave_guard::PendingChange;
use palaclips_engine::EngineConfig;
use palaclips_engine::events::{EngineState, Localized};
use slint::Global;

use crate::ui::{Footer, MainWindow};
use crate::window;
use crate::worker::{Worker, noted};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Capture,
    Audio,
    Settings(Section),
    Onboarding,
}

impl Owner {
    // The page of the rail it is on: the first launch comes before them.
    pub fn view(self) -> Option<View> {
        match self {
            Self::Capture => Some(View::Capture),
            Self::Audio => Some(View::Audio),
            Self::Settings(_) => Some(View::Settings),
            Self::Onboarding => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Capture => View::Capture.name_key(),
            Self::Audio => View::Audio.name_key(),
            Self::Settings(section) => section.name_key(),
            Self::Onboarding => "onboarding.title",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        let sections = Section::ALL.map(Self::Settings);
        let mut owners = [Self::Capture, Self::Audio].into_iter().chain(sections);
        owners.find(|owner| owner.id() == id)
    }
}

pub struct PageDraft {
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    owner: Cell<Owner>,
    draft: RefCell<ConfigDraft>,
    error: RefCell<Option<(Option<Owner>, Localized)>>,
    armed: Cell<bool>,
}

impl PageDraft {
    pub fn new(core: &Arc<AppCore>, worker: &Rc<Worker>, owner: Owner) -> Self {
        let draft = Self {
            core: core.clone(),
            worker: worker.clone(),
            owner: Cell::new(owner),
            draft: RefCell::default(),
            error: RefCell::default(),
            armed: Cell::default(),
        };
        draft.armed.set(core.state() != EngineState::Idle);
        draft
    }

    // The draft of the settings goes from one section to the next.
    pub fn belongs_to(&self, owner: Owner) {
        if self.owner.replace(owner) != owner {
            self.forget_the_messages();
        }
    }

    pub fn armed(&self) -> bool {
        self.armed.get()
    }

    pub fn recording(&self) -> bool {
        self.core.state() == EngineState::Recording
    }

    pub fn saved(&self) -> EngineConfig {
        self.core.config()
    }

    pub fn config(&self) -> EngineConfig {
        self.draft.borrow().draft(&self.saved())
    }

    pub fn pending(&self) -> Option<PendingChange> {
        let draft = self.draft.borrow();
        draft.pending(
            self.owner.get().id(),
            &self.saved(),
            self.armed(),
            self.recording(),
        )
    }

    pub fn draw_footer(&self, ui: &MainWindow) {
        let language = self.core.language();
        let draft = self.draft.borrow();
        let said = |key: Option<&str>| key.map(|key| text(language, key)).unwrap_or_default();
        let error = self.error.borrow();
        let error = error.as_ref().map(|(_, error)| message(language, error));
        let warning = draft.warning_key(&self.saved(), self.armed(), self.recording());
        let notice = draft.notice_key(&self.saved(), self.armed());
        let shown = Footer::get(ui);
        shown.set_error(error.unwrap_or_default().into());
        shown.set_warning(said(warning).into());
        shown.set_notice(said(notice).into());
    }

    pub fn change(&self, next: &EngineConfig) {
        let save = self
            .draft
            .borrow_mut()
            .change(&self.saved(), next, self.armed());
        *self.error.borrow_mut() = None;
        self.after_change(save);
    }

    pub fn edit(&self, change: impl FnOnce(&mut EngineConfig)) {
        let mut config = self.config();
        change(&mut config);
        self.change(&config);
    }

    // Saved now, even while the replay runs. What follows a save that went well does not wait for the page.
    pub fn commit(&self, next: &EngineConfig, then: fn(&AppCore)) -> Option<u64> {
        let save = self.draft.borrow_mut().commit(&self.saved(), next);
        *self.error.borrow_mut() = None;
        let number = save.as_ref().map(|save| save.number);
        if let Some(save) = save {
            self.send(save, then);
        }
        self.changed();
        number
    }

    pub fn restart_key(&self) -> Option<&'static str> {
        self.armed().then_some(restart_key(self.recording()))
    }

    // The number of the save to wait for, when something was left to save.
    pub fn apply(&self) -> Option<u64> {
        let save = self.draft.borrow_mut().apply();
        *self.error.borrow_mut() = None;
        let number = save.as_ref().map(|save| save.number);
        self.after_change(save);
        number
    }

    pub fn cancel(&self) {
        self.draft.borrow_mut().cancel();
        self.changed();
    }

    pub fn engine_state(&self, state: EngineState) {
        let was_armed = self.armed.replace(state != EngineState::Idle);
        let save = was_armed.then(|| self.left_by_the_replay()).flatten();
        self.after_change(save);
    }

    fn left_by_the_replay(&self) -> Option<Save> {
        if self.armed() {
            return None;
        }
        self.draft.borrow_mut().disarmed(&self.saved())
    }

    // The error goes to the caller, who knows where it can be seen.
    pub fn answered(
        &self,
        save: &Save,
        answer: Result<EngineConfig, Localized>,
    ) -> Result<(), Localized> {
        let answer = answer.map(|config| {
            self.draft.borrow_mut().saved(save, &config);
            // The replay that stops saves by itself: a refusal nobody has read yet stays.
            if !save.after_disarming {
                let own = |(from, _): &mut (Option<Owner>, _)| *from == Some(self.owner.get());
                self.error.borrow_mut().take_if(own);
            }
        });
        if answer.is_err() {
            self.draft.borrow_mut().failed(&self.saved());
        }
        self.after_change(self.left_by_the_replay());
        answer
    }

    pub fn fail(&self, from: Option<Owner>, error: Localized) {
        *self.error.borrow_mut() = Some((from, error));
        self.changed();
    }

    // What went wrong there went well since.
    pub fn over(&self, from: Owner) {
        let its_own = |(said, _): &mut (Option<Owner>, _)| *said == Some(from);
        if self.error.borrow_mut().take_if(its_own).is_some() {
            self.changed();
        }
    }

    // The page opens again: what it said before it was left is over.
    pub fn forget_the_messages(&self) {
        *self.error.borrow_mut() = None;
        self.forget_the_notice();
    }

    pub fn forget_the_notice(&self) {
        self.draft.borrow_mut().forget_the_notice();
    }

    fn after_change(&self, save: Option<Save>) {
        if let Some(save) = save {
            self.send(save, |_| {});
        }
        self.changed();
    }

    fn send(&self, save: Save, then: fn(&AppCore)) {
        let core = self.core.clone();
        let owner = self.owner.get();
        let patch = save.patch.clone();
        self.worker.act(
            Vec::new(),
            move |_| noted(core.set_config(patch), owner.id()).inspect(|_| then(&core)),
            move |page, answer| page.config_saved(owner, &save, answer),
        );
    }

    fn changed(&self) {
        let owner = self.owner.get();
        window::with_page(|page| page.draft_changed(owner));
    }
}

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::config_draft::{ConfigDraft, Save, restart_key};
use palaclips_app_core::view::leave_guard::PendingChange;
use palaclips_engine::EngineConfig;
use palaclips_engine::events::{EngineState, Localized};
use slint::SharedString;

use crate::window;
use crate::worker::Worker;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Capture,
    Audio,
}

impl Owner {
    pub fn id(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::Audio => "audio",
        }
    }

    fn name_key(self) -> &'static str {
        match self {
            Self::Capture => "nav.capture",
            Self::Audio => "nav.audio",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        [Self::Capture, Self::Audio]
            .into_iter()
            .find(|owner| owner.id() == id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FooterText {
    pub error: SharedString,
    pub warning: SharedString,
    pub notice: SharedString,
}

pub struct PageDraft {
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    owner: Owner,
    draft: RefCell<ConfigDraft>,
    error: RefCell<Option<Localized>>,
    armed: Cell<bool>,
}

impl PageDraft {
    pub fn new(core: &Arc<AppCore>, worker: &Rc<Worker>, owner: Owner) -> Self {
        let draft = Self {
            core: core.clone(),
            worker: worker.clone(),
            owner,
            draft: RefCell::default(),
            error: RefCell::default(),
            armed: Cell::default(),
        };
        draft.armed.set(draft.state() != EngineState::Idle);
        draft
    }

    fn state(&self) -> EngineState {
        self.core
            .status()
            .map(|status| status.state)
            .unwrap_or_default()
    }

    pub fn armed(&self) -> bool {
        self.armed.get()
    }

    pub fn saved(&self) -> EngineConfig {
        self.core.config()
    }

    pub fn config(&self) -> EngineConfig {
        self.draft.borrow().draft(&self.saved())
    }

    pub fn pending(&self) -> Option<PendingChange> {
        let recording = self.state() == EngineState::Recording;
        let draft = self.draft.borrow();
        draft.pending(
            self.owner.name_key(),
            &self.saved(),
            self.armed(),
            recording,
        )
    }

    pub fn footer(&self) -> FooterText {
        let language = self.core.language();
        let recording = self.state() == EngineState::Recording;
        let draft = self.draft.borrow();
        let said = |key: Option<&str>| key.map(|key| text(language, key)).unwrap_or_default();
        FooterText {
            error: self
                .error
                .borrow()
                .as_ref()
                .map(|error| palaclips_app_core::i18n::render(language, error))
                .unwrap_or_default()
                .into(),
            warning: said(draft.warning_key(&self.saved(), self.armed(), recording)).into(),
            notice: said(draft.notice_key()).into(),
        }
    }

    pub fn change(&self, next: &EngineConfig) {
        let save = self
            .draft
            .borrow_mut()
            .change(&self.saved(), next, self.armed());
        *self.error.borrow_mut() = None;
        self.after_change(save);
    }

    // Saved now, even while the replay runs.
    pub fn commit(&self, next: &EngineConfig) {
        let save = self.draft.borrow_mut().commit(&self.saved(), next);
        self.after_change(save);
    }

    // What the user is told before a change that restarts the replay.
    pub fn restart_key(&self) -> Option<&'static str> {
        let recording = self.state() == EngineState::Recording;
        self.armed().then_some(restart_key(recording))
    }

    // False when nothing was left to save: nobody will answer.
    pub fn apply(&self) -> bool {
        let save = self.draft.borrow_mut().apply();
        let sent = save.is_some();
        self.after_change(save);
        sent
    }

    pub fn cancel(&self) {
        self.draft.borrow_mut().cancel();
        self.changed();
    }

    pub fn engine_state(&self, state: EngineState) {
        let was_armed = self.armed.replace(state != EngineState::Idle);
        let save = (was_armed && !self.armed())
            .then(|| self.draft.borrow_mut().disarmed(&self.saved()))
            .flatten();
        self.after_change(save);
    }

    pub fn answered(&self, save: &Save, answer: Result<EngineConfig, Localized>) -> bool {
        let succeeded = answer.is_ok();
        match answer {
            Ok(config) => self.draft.borrow_mut().saved(save, &config),
            Err(error) => {
                self.draft.borrow_mut().failed();
                *self.error.borrow_mut() = Some(error);
            }
        }
        self.changed();
        succeeded
    }

    fn after_change(&self, save: Option<Save>) {
        if let Some(save) = save {
            *self.error.borrow_mut() = None;
            self.send(save);
        }
        self.changed();
    }

    fn send(&self, save: Save) {
        let core = self.core.clone();
        let owner = self.owner;
        let patch = save.patch.clone();
        self.worker.run(
            move |_| core.set_config(patch),
            move |answer| window::with_page(|page| page.config_saved(owner, &save, answer)),
        );
    }

    fn changed(&self) {
        let owner = self.owner;
        window::with_page(|page| page.draft_changed(owner));
    }
}

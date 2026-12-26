use std::cell::RefCell;

use palaclips_app_core::view::destination::{Destination, Section};
use palaclips_app_core::view::leave_guard::{LeaveChoice, LeaveGuard, LeaveStep, LeaveText};
use palaclips_app_core::view::navigation::Move;
use palaclips_app_core::view::quit::QuitText;
use palaclips_engine::events::Localized;
use slint::Global;

use super::Page;
use crate::draft::Owner;
use crate::player::ClipToPlay;
use crate::ui::{LeaveRequest, MainWindow, QuitRequest, Shell, Typing};
use crate::window;

#[cfg(test)]
use palaclips_app_core::view::leave_guard::PendingChange;

#[derive(Debug)]
pub enum LeaveAction {
    Open(Destination, Move),
    Play(Box<ClipToPlay>, Move),
    Close,
}

// The saves that still have to be answered, and whether those already answered did well.
#[derive(Debug)]
struct Applying {
    awaited: Vec<(Owner, u64)>,
    well: bool,
}

#[derive(Debug, Default)]
pub struct Leaving {
    guard: RefCell<LeaveGuard<LeaveAction>>,
    applying: RefCell<Option<Applying>>,
}

impl Leaving {
    #[cfg(test)]
    pub fn expect_a_change(&self, change: PendingChange) {
        self.guard.borrow_mut().set(change.page, change);
    }

    // How the saves went, once the last awaited one is answered. An older save is not one of them.
    fn answered(&self, save: (Owner, u64), well: bool) -> Option<bool> {
        let mut applying = self.applying.borrow_mut();
        let left = applying.as_mut()?;
        let place = left.awaited.iter().position(|awaited| *awaited == save)?;
        left.awaited.remove(place);
        left.well &= well;
        if !left.awaited.is_empty() {
            return None;
        }
        applying.take().map(|answered| answered.well)
    }
}

// A field gives its value at the turn after it lost the focus: https://github.com/slint-ui/slint/blob/v1.19.1/internal/core/properties/change_tracker.rs#L237
pub fn end_typing(ui: &MainWindow) {
    Typing::get(ui).invoke_end();
    slint::platform::update_timers_and_animations();
}

impl Page {
    pub fn draft_changed(&self, owner: Owner) {
        let mut guard = self.leaving.guard.borrow_mut();
        match self.draft_of(owner).pending() {
            Some(change) => guard.set(owner.id(), change),
            None => guard.clear(owner.id()),
        }
        drop(guard);
        let mut parts = self.parts().into_iter();
        if let Some(part) = parts.find(|part| Some(part.view()) == owner.view()) {
            part.refresh();
        }
        if owner == Owner::Onboarding {
            self.onboarding.refresh();
        }
    }

    pub(super) fn end_draft(&self, applies: bool) {
        let Some(owner) = self.draft_in_front() else {
            return;
        };
        let draft = self.draft_of(owner);
        if applies {
            draft.apply();
        } else {
            draft.cancel();
        }
        match owner {
            Owner::Capture => self.capture.draft_ended(),
            Owner::Audio => self.audio.draft_ended(),
            Owner::Settings(_) => self.settings.draft_ended(),
            Owner::Onboarding => {}
        }
    }

    pub fn may_close(&self) -> bool {
        self.asked_to_leave(LeaveAction::Close).is_some()
    }

    // One question at a time: changes that are being applied keep theirs.
    pub fn ask_to_quit(&self, question: QuitText) {
        self.choose(LeaveChoice::Stay);
        self.player.forget_the_question();
        if self.leaving.guard.borrow().asking().is_none() {
            Shell::get(&self.ui).set_quit_asked(question.into());
        }
    }

    // What quitting would stop may end while the question is on screen.
    pub fn refresh_quit_question(&self) {
        let shell = Shell::get(&self.ui);
        if shell.get_quit_asked().open {
            let question = self.core.quit_question();
            shell.set_quit_asked(question.map(QuitRequest::from).unwrap_or_default());
        }
    }

    fn asked_to_leave(&self, action: LeaveAction) -> Option<LeaveAction> {
        end_typing(&self.ui);
        self.player.forget_the_question();
        let allowed = self.leaving.guard.borrow_mut().leave(action);
        if allowed.is_none() {
            Shell::get(&self.ui).set_quit_asked(QuitRequest::default());
        }
        self.show_leave_request();
        allowed
    }

    pub(super) fn leave(&self, leaves: bool, action: LeaveAction) {
        let allowed = if leaves {
            self.asked_to_leave(action)
        } else {
            Some(action)
        };
        if let Some(action) = allowed {
            self.follow(action);
        }
    }

    fn follow(&self, action: LeaveAction) {
        match action {
            LeaveAction::Close => {
                window::leave(self);
            }
            LeaveAction::Play(found, step) => self.play(*found, step),
            LeaveAction::Open(destination, step) => self.go_to(&destination, step),
        }
        self.tell_unread(Owner::Audio, || self.audio.take_unread_refusal());
        let storage = Owner::Settings(Section::Storage);
        self.tell_unread(storage, || self.settings.storage().take_unread_refusal());
    }

    fn tell_unread(&self, owner: Owner, take: impl FnOnce() -> Option<Localized>) {
        if !self.is_in_front(owner)
            && let Some(refused) = take()
        {
            self.fail_from(owner, refused);
        }
    }

    pub(super) fn choose(&self, choice: LeaveChoice) {
        let step = self.leaving.guard.borrow_mut().choose(choice);
        let action = match step {
            LeaveStep::Wait => None,
            LeaveStep::Apply(pages) => self.apply_before_leaving(&pages),
            LeaveStep::Discard { pages, then } => {
                let drafts = pages.iter().filter_map(|id| Owner::of(id));
                drafts.for_each(|owner| self.draft_of(owner).cancel());
                Some(then)
            }
        };
        self.show_leave_request();
        if let Some(action) = action {
            self.follow(action);
        }
    }

    // The answers come later: the dialog waits for them with its buttons off.
    fn apply_before_leaving(&self, pages: &[&'static str]) -> Option<LeaveAction> {
        let drafts = pages.iter().filter_map(|id| Owner::of(id));
        let sent = drafts.filter_map(|owner| Some((owner, self.draft_of(owner).apply()?)));
        let awaited: Vec<(Owner, u64)> = sent.collect();
        if awaited.is_empty() {
            return self.leaving.guard.borrow_mut().applied(true);
        }
        *self.leaving.applying.borrow_mut() = Some(Applying {
            awaited,
            well: true,
        });
        None
    }

    pub(super) fn saved_before_leaving(&self, save: (Owner, u64), well: bool) {
        let Some(well) = self.leaving.answered(save, well) else {
            return;
        };
        let action = self.leaving.guard.borrow_mut().applied(well);
        self.show_leave_request();
        if let Some(action) = action {
            self.follow(action);
        }
    }

    fn show_leave_request(&self) {
        let asked = self.leaving.guard.borrow().asking();
        let request = asked.map(|changes| LeaveText::new(self.core.language(), &changes));
        let mut request = request.map(LeaveRequest::from).unwrap_or_default();
        request.applying = self.leaving.applying.borrow().is_some();
        Shell::get(&self.ui).set_leave(request);
    }
}

impl From<QuitText> for QuitRequest {
    fn from(text: QuitText) -> Self {
        Self {
            open: true,
            title: text.title.into(),
            body: text.body.into(),
            stay: text.stay.into(),
        }
    }
}

impl From<LeaveText> for LeaveRequest {
    fn from(text: LeaveText) -> Self {
        Self {
            open: true,
            pages: text.pages.into(),
            warning: text.warning.into(),
            apply: text.apply.into(),
            restarts: text.restarts,
            applying: false,
        }
    }
}

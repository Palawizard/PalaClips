use std::path::PathBuf;
use std::rc::Rc;

use palaclips_app_core::hotkeys::HotkeyAction;
use palaclips_app_core::settings::DiscordPlan;
use palaclips_app_core::status::HOTKEYS_TAKEN;
use palaclips_app_core::view::audio::device_id;
use palaclips_app_core::view::onboarding::choices::{Answer, DEFAULT_SAVE_KEYS};
use palaclips_app_core::view::onboarding::{Question, Step};
use palaclips_app_core::view::settings::general::Choice;
use palaclips_engine::events::Localized;
use slint::{ComponentHandle, Global};

use super::{OWNER, OnboardingPage, Picked};
use crate::audio::system::devices;
use crate::ui::Onboarding;
use crate::worker::noted;
use crate::{dialogs, window};

// What an answer asks for besides the settings of the engine.
impl OnboardingPage {
    pub(super) fn pick_folder(self: &Rc<Self>, card: usize) {
        self.state.borrow_mut().picking = true;
        let page = Rc::downgrade(self);
        let asked = dialogs::pick_folder(
            self.ui.window(),
            self.core.language(),
            "dialog.clipsDir",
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

    pub(super) fn folder_picked(self: &Rc<Self>, card: usize, folder: Option<PathBuf>) {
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
    pub(super) fn try_folder(&self, card: usize, folder: Option<PathBuf>) {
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
                let save = folder.and_then(|folder| {
                    let mut config = self.draft.config();
                    config.storage.clips_dir = Some(folder);
                    self.draft.commit(&config, |_| {})
                });
                if save.is_none() {
                    self.folder_kept();
                }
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

    pub(super) fn folder_kept(&self) {
        self.state.borrow_mut().folder_refused = false;
    }

    pub(super) fn take_the_plan(self: &Rc<Self>, card: usize, plan: DiscordPlan) {
        let changed = Choice::Discord(plan).save(&self.core);
        match noted(changed, OWNER.id()) {
            Ok(()) => self.light(card, None),
            Err(error) => self.draft.fail(None, error),
        }
    }

    pub(super) fn take_the_default_keys(self: &Rc<Self>, card: usize) {
        let action = HotkeyAction::SaveReplay;
        let works = !self.core.unavailable_hotkeys().contains(&action);
        let in_place = self.core.hotkeys().save_replay.as_deref() == Some(DEFAULT_SAVE_KEYS);
        if works && in_place {
            return self.light(card, None);
        }
        let changed = self
            .core
            .set_hotkey(action, Some(DEFAULT_SAVE_KEYS.to_owned()));
        match noted(changed, OWNER.id()) {
            Ok(()) => self.light(card, None),
            Err(error) if error.code == HOTKEYS_TAKEN => {
                let choices = self.state.borrow().choices.clone();
                let other = choices
                    .iter()
                    .position(|one| one.answer == Answer::OtherKeys);
                self.ask_for_keys(other.unwrap_or(card));
                // The field already says that the shortcut in place is taken.
                if !in_place {
                    self.settings.hotkeys().refuse(action, error);
                }
            }
            Err(error) => self.draft.fail(None, error),
        }
    }

    pub(super) fn ask_for_keys(&self, card: usize) {
        self.settings.hotkeys().open();
        self.state.borrow_mut().detailed = Some(card);
        let shown = Onboarding::get(&self.ui);
        shown.set_keys_asked(shown.get_keys_asked().wrapping_add(1));
    }

    pub(super) fn list_microphones(&self) {
        self.worker.run(
            |_| noted(devices(true), OWNER.id()),
            |inputs| {
                window::with_page(|page| {
                    let page = page.onboarding();
                    page.state.borrow_mut().inputs.answered(inputs);
                    page.refresh();
                });
            },
        );
    }

    pub(super) fn choose_device(&self, index: i32) {
        if let Some(id) = self.models.devices.at(index) {
            let mut config = self.draft.config();
            config.audio.microphone_device_id = device_id(&id);
            self.draft.commit(&config, |_| {});
        }
    }
}

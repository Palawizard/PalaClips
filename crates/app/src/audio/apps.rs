use palaclips_app_core::i18n::Language;
use palaclips_app_core::system::PickedApp;
use palaclips_app_core::view::audio::candidates::{Candidate, available, in_shown_order};
use palaclips_app_core::view::audio::{is_tracked, with_game_app, with_new_app};
use palaclips_engine::events::Localized;
use slint::Global;

use super::AudioPage;
use crate::draft::Owner;
use crate::page::Page;
use crate::ui::Audio;

impl AudioPage {
    pub(super) fn candidates(&self) -> Vec<Candidate> {
        let state = self.state.borrow();
        let config = self.draft.config();
        let search = Audio::get(&self.ui).get_search();
        let open = state.open(&config);
        let fresh = available(&open, &config.audio, &search, &state.heard, self.now_ms());
        in_shown_order(fresh, &state.candidates, state.has_the_focus_in_the_list())
    }

    pub(super) fn add(&self, exe: &str) {
        let mut candidates = self.candidates().into_iter();
        if let Some(found) = candidates.find(|candidate| candidate.exe == exe) {
            self.add_track(&found.exe, &found.name);
        }
    }

    fn add_track(&self, exe: &str, name: &str) {
        self.state.borrow_mut().refusal = None;
        if self.state.borrow().choosing_game {
            return self.follow_for_the_game(Some(exe));
        }
        self.change(|audio| with_new_app(audio, exe, name));
        self.focus_the_tracks();
    }

    pub(super) fn follow_for_the_game(&self, exe: Option<&str>) {
        self.state.borrow_mut().choosing_game = false;
        self.change(|audio| with_game_app(audio, exe));
        self.focus_the_tracks();
    }

    pub(super) fn choose_game_app(&self) {
        let mut state = self.state.borrow_mut();
        state.refusal = None;
        state.choosing_game = true;
        drop(state);
        self.refresh();
        let shown = Audio::get(&self.ui);
        shown.set_search_requests(shown.get_search_requests().wrapping_add(1));
    }

    pub(super) fn leave_game_choice(&self) {
        let mut state = self.state.borrow_mut();
        state.refusal = None;
        state.choosing_game = false;
        drop(state);
        self.refresh();
        self.focus_the_tracks();
    }

    // The list may move again at the next levels only: right now, the focus may just go to another of its lines.
    pub(super) fn hold(&self, exe: &str, holds: bool) {
        let mut state = self.state.borrow_mut();
        if holds {
            state.held = Some(exe.to_owned());
        } else if state.held.as_deref() == Some(exe) {
            state.held = None;
        }
    }

    pub(super) fn browse(&self) {
        self.state.borrow_mut().refusal = None;
        self.refresh();
        if let Err(error) = self.browser.ask() {
            self.refuse(error);
        }
    }

    pub(super) fn picked(&self, page: &Page, answer: Result<PickedApp, Localized>) {
        let refusal = match answer {
            Ok(app) if is_tracked(&self.draft.config().audio, &app.exe_name) => {
                Localized::new("app_already_tracked").with("name", app.app_name)
            }
            Ok(app) => return self.add_track(&app.exe_name, &app.app_name),
            Err(error) => error,
        };
        if page.is_in_front(Owner::Audio) {
            self.refuse(refusal);
        } else {
            page.fail_from(Owner::Audio, refusal);
        }
    }

    fn refuse(&self, refusal: Localized) {
        self.state.borrow_mut().refusal = Some(refusal);
        self.refresh();
    }

    pub(super) fn draw_messages_of_the_apps(&self, language: Language) {
        let shown = Audio::get(&self.ui);
        let state = self.state.borrow();
        shown.set_browse_error(state.refusal_text(language).into());
        shown.set_apps_error(state.apps.error_text(language).into());
        let found = state.candidates.len();
        let nothing = state
            .apps
            .nothing_text(language, &shown.get_search(), found);
        shown.set_no_candidate(nothing.into());
    }
}

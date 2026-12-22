use std::path::Path;

use palaclips_app_core::i18n::Language;
use palaclips_app_core::system::PickedApp;
use palaclips_app_core::view::audio::candidates::{Candidate, available, in_shown_order};
use palaclips_app_core::view::audio::state::Refusal;
use palaclips_app_core::view::audio::{is_tracked, with_new_app};
use palaclips_engine::events::Localized;
use slint::{ComponentHandle, Global};

use super::AudioPage;
use crate::ui::Audio;
use crate::worker::noted;
use crate::{dialogs, window};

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
        self.change(|audio| with_new_app(audio, exe, name));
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
        if self.browsing.replace(true) {
            return;
        }
        self.state.borrow_mut().refusal = None;
        self.refresh();
        let asked = dialogs::pick_application(self.ui.window(), self.core.language(), |picked| {
            window::with_page(|page| page.audio().browsed(picked.as_deref()));
        });
        if let Err(error) = asked {
            self.browsing.set(false);
            self.refuse(Refusal::Unreadable(error));
        }
    }

    // The name of an application is read from its file, which may be on a slow disk.
    fn browsed(&self, path: Option<&Path>) {
        self.browsing.set(false);
        let Some(path) = path.map(Path::to_owned) else {
            // The picker answers the same when it is cancelled and when it breaks.
            tracing::info!("aucune appli choisie dans le sélecteur de fichier");
            return;
        };
        self.worker.run(
            move |_| noted(PickedApp::at(&path), "appli choisie"),
            |answer| window::with_page(|page| page.audio().picked(answer)),
        );
    }

    pub(super) fn picked(&self, answer: Result<PickedApp, Localized>) {
        let refusal = match answer {
            Ok(app) if is_tracked(&self.draft.config().audio, &app.exe_name) => {
                Refusal::AlreadyTracked(app.app_name)
            }
            Ok(app) => return self.add_track(&app.exe_name, &app.app_name),
            Err(error) if !self.shown.get() => {
                window::with_page(|page| page.fail(error));
                return;
            }
            Err(error) => Refusal::Unreadable(error),
        };
        self.refuse(refusal);
    }

    fn refuse(&self, refusal: Refusal) {
        self.state.borrow_mut().refusal = Some(refusal);
        self.refresh();
    }

    pub(super) fn draw_messages_of_the_apps(&self, language: Language) {
        let shown = Audio::get(&self.ui);
        let state = self.state.borrow();
        shown.set_browse_error(state.refusal_text(language).into());
        shown.set_apps_error(state.apps_error(language).into());
        let nothing = state.nothing_text(language, &shown.get_search());
        shown.set_no_candidate(nothing.into());
    }
}

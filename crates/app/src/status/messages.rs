use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::view::alerts::sentence;
use palaclips_app_core::view::status::{empty_hint, empty_hint_words};
use palaclips_engine::events::Localized;
use slint::{Global, SharedString};

use super::{State, StatusPage};
use crate::ui::Status;

impl StatusPage {
    // The empty gallery shows the same hint.
    pub(super) fn show_keys(&self, language: Language) {
        let shown = Status::get(&self.ui);
        let hotkeys = self.core.hotkeys_in_use();
        let keys = hotkeys.save_replay.as_deref();
        let words = empty_hint_words(language, keys).into_iter().map(Into::into);
        self.models.empty_words.replace(words.collect());
        shown.set_empty_hint(empty_hint(language, keys).into());
        shown.set_save_keys(hotkeys.save_replay.unwrap_or_default().into());
        shown.set_record_keys(hotkeys.toggle_recording.unwrap_or_default().into());
    }

    pub(super) fn show_messages(&self, shown: &Status<'_>, state: &State, language: Language) {
        let render = |message: &Option<Localized>| -> SharedString {
            message
                .as_ref()
                .map(|message| sentence(&i18n::render(language, message)))
                .unwrap_or_default()
                .into()
        };
        shown.set_action_error(render(&state.action_error));
        shown.set_notice(render(&state.notice));
        shown.set_clips_error(render(&state.clips_error));
    }
}

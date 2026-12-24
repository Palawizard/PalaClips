use palaclips_app_core::hotkeys::HotkeyAction;
use palaclips_app_core::i18n::Language;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::settings::hotkeys::Saved;
use palaclips_app_core::view::status::{empty_hint, empty_hint_words};
use palaclips_engine::events::Localized;
use slint::{Global, SharedString};

use super::{State, StatusPage};
use crate::ui::Status;

impl StatusPage {
    // The empty gallery shows the same hint.
    pub(super) fn show_keys(&self, language: Language) {
        let shown = Status::get(&self.ui);
        let saved = Saved::read(&self.core);
        let working = |action| saved.shortcut(language, action).working();
        let save = working(HotkeyAction::SaveReplay);
        let record = working(HotkeyAction::ToggleRecording);
        let keys = save.as_deref();
        let words = empty_hint_words(language, keys).into_iter().map(Into::into);
        self.models.empty_words.replace(words.collect());
        shown.set_empty_hint(empty_hint(language, keys).into());
        shown.set_save_keys(save.unwrap_or_default().into());
        shown.set_record_keys(record.unwrap_or_default().into());
    }

    pub(super) fn show_messages(&self, shown: &Status<'_>, state: &State, language: Language) {
        let render = |told: Option<&Localized>| -> SharedString {
            told.map(|told| message(language, told))
                .unwrap_or_default()
                .into()
        };
        shown.set_action_error(render(state.action_error.as_ref()));
        shown.set_notice(render(state.notice.as_ref()));
        shown.set_clips_error(render(state.clips.error()));
    }
}

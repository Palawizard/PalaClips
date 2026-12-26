use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::view::format::{MINUS_INFINITY, UNKNOWN, typed_number};
use palaclips_engine::config::{MICROPHONE_GAIN_RANGE_DB, SYNC_OFFSET_RANGE_MS};
use slint::Global;

use crate::ui::{MainWindow, Numbers, Texts};

pub fn connect(ui: &MainWindow) {
    Texts::get(ui).on_find(|key, language| {
        let mut known = Language::ALL.into_iter();
        let shown = known.find(|known| index(*known) == language);
        i18n::text(shown.unwrap_or(Language::Fr), &key).into()
    });
    Texts::get(ui).set_unknown(UNKNOWN.into());
    Texts::get(ui).set_silence(MINUS_INFINITY.into());
    let numbers = Numbers::get(ui);
    numbers.set_least_offset(*SYNC_OFFSET_RANGE_MS.start());
    numbers.set_most_offset(*SYNC_OFFSET_RANGE_MS.end());
    numbers.set_least_gain(*MICROPHONE_GAIN_RANGE_DB.start() as i32);
    numbers.set_most_gain(*MICROPHONE_GAIN_RANGE_DB.end() as i32);
    numbers.on_typed(|typed, minimum, maximum, value| {
        typed_number(&typed, &(minimum..=maximum)).unwrap_or(value)
    });
}

pub fn set_language(ui: &MainWindow, language: Language) {
    Texts::get(ui).set_language(index(language));
}

fn index(language: Language) -> i32 {
    match language {
        Language::Fr => 0,
        Language::En => 1,
        Language::Es => 2,
        Language::ZhCn => 3,
    }
}

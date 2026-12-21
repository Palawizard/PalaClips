use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::view::audio::typed_number;
use slint::Global;

use crate::ui::{MainWindow, Numbers, Texts};

pub fn connect(ui: &MainWindow) {
    Texts::get(ui).on_find(|key, language| {
        let language = if language == index(Language::En) {
            Language::En
        } else {
            Language::Fr
        };
        i18n::text(language, &key).into()
    });
    Numbers::get(ui).on_typed(|typed, minimum, maximum, value| {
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
    }
}

use palaclips_engine::events::Localized;

use crate::i18n::{Language, text};
use crate::view::alerts::message;

// What the player shows of the last work it was asked for: an export or a compression.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkLine {
    pub label: String,
    pub running: bool,
    // Other files go first.
    pub waits: bool,
    pub done: f64,
    pub percent: String,
    pub result: String,
    pub shows_file: bool,
    pub stopped: String,
    pub trouble: String,
}

// The failure comes first, then what the written file misses.
pub fn said_together<'a>(
    language: Language,
    troubles: impl IntoIterator<Item = &'a Localized>,
) -> String {
    let troubles = troubles.into_iter();
    let told: Vec<String> = troubles.map(|told| message(language, told)).collect();
    told.join(" ")
}

pub fn text_if(there: bool, language: Language, key: &str) -> String {
    if there {
        text(language, key)
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_went_wrong_comes_before_what_the_file_misses_on_one_line() {
        let failed = Localized::new("disk_full");
        let late = Localized::new("export_sound_late").with("tracks", "2");
        let alone = said_together(Language::Fr, [&late]);
        assert!(alone.starts_with("Du son manque"), "{alone}");
        let both = said_together(Language::Fr, [&failed, &late]);
        assert!(both.ends_with(&format!(" {alone}")), "{both}");
        assert_eq!(said_together(Language::Fr, []), "");
    }
}

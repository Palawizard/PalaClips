use palaclips_engine::capture::TargetInfo;
use palaclips_engine::sources::AppSession;

use crate::i18n::{Language, text};
use crate::view::alerts::message;
use crate::view::last_list::LastList;

#[derive(Debug, Default)]
pub struct OpenApps {
    pub sessions: LastList<AppSession>,
    pub windows: LastList<TargetInfo>,
}

impl OpenApps {
    // Before that, an application that is not found may still be open.
    pub fn are_known(&self) -> bool {
        self.sessions.is_known() && self.windows.is_known()
    }

    pub fn error_text(&self, language: Language) -> String {
        let error = self.sessions.error().or(self.windows.error());
        error.map_or_else(String::new, |error| message(language, error))
    }

    pub fn nothing_text(&self, language: Language, search: &str, found: usize) -> String {
        if !self.are_known() || found > 0 {
            return String::new();
        }
        let key = if search.trim().is_empty() {
            "settings.audio.noOther"
        } else {
            "settings.audio.noMatch"
        };
        text(language, key)
    }
}

pub fn matches(search: &str, name: &str, exe: &str) -> bool {
    let needle = search.trim().to_lowercase();
    [name, exe]
        .iter()
        .any(|text| text.to_lowercase().contains(&needle))
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::Localized;

    use super::*;

    #[test]
    fn an_empty_list_only_says_why_once_it_is_known() {
        let said = |apps: &OpenApps, search, found| apps.nothing_text(Language::Fr, search, found);
        assert_eq!(said(&OpenApps::default(), "", 0), "");
        let refused = || Localized::new("internal_error");
        for other_is_refused in [false, true] {
            let mut only_windows = OpenApps::default();
            let mut only_sounds = OpenApps::default();
            only_windows.windows.answered(Ok(Vec::new()));
            only_sounds.sessions.answered(Ok(Vec::new()));
            if other_is_refused {
                only_windows.sessions.answered(Err(refused()));
                only_sounds.windows.answered(Err(refused()));
            }
            for half in [only_windows, only_sounds] {
                assert!(!half.are_known());
                assert_eq!(said(&half, "", 0), "");
                let error = half.error_text(Language::Fr);
                assert_eq!(error.is_empty(), !other_is_refused, "{error}");
            }
        }
        let mut apps = OpenApps::default();
        apps.windows.answered(Ok(Vec::new()));
        apps.sessions.answered(Ok(Vec::new()));
        assert_eq!(said(&apps, "  ", 0), "Aucune autre appli ouverte.");
        assert_eq!(said(&apps, "zoom", 0), "Aucune appli ne correspond.");
        assert_eq!(said(&apps, "zoom", 1), "");
    }

    #[test]
    fn an_application_is_searched_by_its_name_or_its_file() {
        for (search, found) in [
            ("", true),
            (" VISUAL ", true),
            ("code.E", true),
            ("vs", false),
        ] {
            let matched = matches(search, "Visual Studio Code", "Code.exe");
            assert_eq!(matched, found, "{search}");
        }
    }
}

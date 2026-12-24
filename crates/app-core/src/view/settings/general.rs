use palaclips_engine::events::Localized;
use serde_json::json;

use crate::AppCore;
use crate::i18n::{Language, LanguageSetting, phrase, text};
use crate::settings::{OnClose, Theme};

pub const THEMES: [Theme; 3] = [Theme::System, Theme::Dark, Theme::Light];
pub const CLOSINGS: [OnClose; 2] = [OnClose::Stay, OnClose::Quit];
pub const LANGUAGES: [LanguageSetting; 4] = [
    LanguageSetting::System,
    LanguageSetting::Fr,
    LanguageSetting::En,
    LanguageSetting::Es,
];

pub fn theme_key(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "settings.general.themes.system",
        Theme::Dark => "settings.general.themes.dark",
        Theme::Light => "settings.general.themes.light",
    }
}

pub fn closing_key(on_close: OnClose) -> &'static str {
    match on_close {
        OnClose::Stay => "settings.general.closings.stay",
        OnClose::Quit => "settings.general.closings.quit",
    }
}

pub fn language_key(language: LanguageSetting) -> &'static str {
    match language {
        LanguageSetting::System => "settings.general.languages.system",
        LanguageSetting::Fr => "settings.general.languages.fr",
        LanguageSetting::En => "settings.general.languages.en",
        LanguageSetting::Es => "settings.general.languages.es",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Autostart(bool),
    Sound(bool),
    Toast(bool),
    FullMixMuted(bool),
    PlayOnClick(bool),
    OnClose(OnClose),
    Theme(Theme),
    Language(LanguageSetting),
}

impl Choice {
    pub fn save(self, core: &AppCore) -> Result<(), Localized> {
        match self {
            Self::Autostart(enabled) => core.set_autostart(enabled),
            Self::Sound(on) => core.update(|settings| settings.feedback.sound = on),
            Self::Toast(on) => core.update(|settings| settings.feedback.toast = on),
            Self::FullMixMuted(muted) => core.set_full_mix_muted(muted),
            Self::PlayOnClick(plays) => {
                core.update(|settings| settings.player.play_on_click = plays)
            }
            Self::OnClose(on_close) => core.update(|settings| settings.on_close = on_close),
            Self::Theme(theme) => core.update(|settings| settings.theme = theme),
            Self::Language(language) => core.set_language(language).map(|_| ()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    // Unknown until Windows was asked.
    pub autostart: Option<bool>,
    pub sound: bool,
    pub toast: bool,
    pub full_mix_muted: bool,
    pub play_on_click: bool,
    pub on_close: OnClose,
    pub theme: Theme,
    pub language: LanguageSetting,
}

impl Preferences {
    pub fn saved(core: &AppCore, autostart: Option<bool>) -> Self {
        let feedback = core.feedback();
        let player = core.player();
        Self {
            autostart,
            sound: feedback.sound,
            toast: feedback.toast,
            full_mix_muted: player.mute_full_mix,
            play_on_click: player.play_on_click,
            on_close: core.on_close(),
            theme: core.theme(),
            language: core.language_setting(),
        }
    }

    pub fn with(mut self, choice: Choice) -> Self {
        match choice {
            Choice::Autostart(enabled) => self.autostart = Some(enabled),
            Choice::Sound(on) => self.sound = on,
            Choice::Toast(on) => self.toast = on,
            Choice::FullMixMuted(muted) => self.full_mix_muted = muted,
            Choice::PlayOnClick(plays) => self.play_on_click = plays,
            Choice::OnClose(on_close) => self.on_close = on_close,
            Choice::Theme(theme) => self.theme = theme,
            Choice::Language(language) => self.language = language,
        }
        self
    }
}

pub fn diagnostic_help(language: Language, exported: Option<&str>) -> String {
    match exported {
        Some(name) => {
            let named = [("name", json!(name))];
            phrase(language, "settings.general.diagnosticSaved", &named)
        }
        None => text(language, "settings.general.diagnosticHelp"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestApp;

    #[test]
    fn every_choice_is_shown_at_once_and_read_back_once_saved() {
        let app = TestApp::with_engine("general-choices");
        let before = Preferences::saved(&app.core, Some(false));
        let choices = [
            Choice::Autostart(true),
            Choice::Sound(!before.sound),
            Choice::Toast(!before.toast),
            Choice::FullMixMuted(!before.full_mix_muted),
            Choice::PlayOnClick(!before.play_on_click),
            Choice::OnClose(OnClose::Quit),
            Choice::Theme(Theme::Light),
            Choice::Language(LanguageSetting::En),
            Choice::Language(LanguageSetting::Es),
        ];
        let mut wanted = before;
        for choice in choices {
            let shown = wanted.with(choice);
            assert_ne!(shown, wanted, "{choice:?}");
            choice.save(&app.core).expect("saved");
            let autostart = app.core.autostart().expect("autostart");
            assert_eq!(Preferences::saved(&app.core, Some(autostart)), shown);
            wanted = shown;
        }
    }

    #[test]
    fn every_theme_and_every_language_can_be_chosen_by_its_name() {
        let names = |language| {
            let themes = THEMES.map(|theme| text(language, theme_key(theme)));
            let languages = LANGUAGES.map(|known| text(language, language_key(known)));
            (themes, languages)
        };
        let expected = |themes: [&str; 3], system: &str| {
            let languages = [system, "Français", "English", "Español"];
            (themes.map(str::to_owned), languages.map(str::to_owned))
        };
        let french = expected(["Système", "Sombre", "Clair"], "Système");
        assert_eq!(names(Language::Fr), french);
        let english = expected(["System", "Dark", "Light"], "System");
        assert_eq!(names(Language::En), english);
        let spanish = expected(["Sistema", "Oscuro", "Claro"], "Sistema");
        assert_eq!(names(Language::Es), spanish);
    }

    #[test]
    fn the_help_of_the_diagnostic_names_the_file_that_was_saved() {
        let help = |exported| diagnostic_help(Language::Fr, exported);
        assert_eq!(help(Some("a.zip")), "Enregistré : a.zip");
        assert!(help(None).starts_with("Un zip"));
    }
}

use palaclips_engine::events::Localized;
use serde_json::json;

use crate::AppCore;
use crate::i18n::{Language, LanguageSetting, phrase, text};
use crate::settings::{AutoArm, DiscordPlan, OnClose, Opening, Settings, Theme};
use crate::view::choices::{Offer, with_current};
use crate::view::compress::target;
use crate::view::drafts::CompressOptions;
use crate::view::settings::quality::duration;

pub const THEMES: [Theme; 3] = [Theme::System, Theme::Dark, Theme::Light];
const DELAYS: [u32; 4] = [0, 30, 60, 300];
pub const CLOSINGS: [OnClose; 2] = [OnClose::Stay, OnClose::Quit];
pub const LANGUAGES: [LanguageSetting; 5] = [
    LanguageSetting::System,
    LanguageSetting::Fr,
    LanguageSetting::En,
    LanguageSetting::Es,
    LanguageSetting::ZhCn,
];

pub const OPENINGS: [Opening; 3] = [Opening::Separate, Opening::FullMix, Opening::Everything];

pub const DISCORD_PLANS: [DiscordPlan; 3] = [
    DiscordPlan::Free,
    DiscordPlan::NitroBasic,
    DiscordPlan::Nitro,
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

pub fn opening_key(opening: Opening) -> &'static str {
    match opening {
        Opening::Separate => "settings.playback.openings.separate",
        Opening::FullMix => "settings.playback.openings.fullMix",
        Opening::Everything => "settings.playback.openings.everything",
    }
}

pub fn discord_key(plan: DiscordPlan) -> &'static str {
    match plan {
        DiscordPlan::Free => "settings.playback.discordPlans.free",
        DiscordPlan::NitroBasic => "settings.playback.discordPlans.nitroBasic",
        DiscordPlan::Nitro => "settings.playback.discordPlans.nitro",
    }
}

pub fn delays(language: Language, saved: u32) -> Vec<Offer<u32>> {
    let named = |delay: u32| match delay {
        0 => text(language, "settings.general.autoArmAtOnce"),
        seconds => duration(language, seconds),
    };
    let offers = with_current(&DELAYS, saved).into_iter();
    offers
        .map(|delay| Offer::new(delay, named(delay)))
        .collect()
}

pub fn language_key(language: LanguageSetting) -> &'static str {
    match language {
        LanguageSetting::System => "settings.general.languages.system",
        LanguageSetting::Fr => "settings.general.languages.fr",
        LanguageSetting::En => "settings.general.languages.en",
        LanguageSetting::Es => "settings.general.languages.es",
        LanguageSetting::ZhCn => "settings.general.languages.zhCN",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Autostart(bool),
    Sound(bool),
    Toast(bool),
    Opening(Opening),
    PlayOnClick(bool),
    AskBeforeReplacing(bool),
    Discord(DiscordPlan),
    AutoArm(bool),
    AutoArmDelay(u32),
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
            Self::Opening(opening) => core.update(|settings| settings.player.open_with(opening)),
            Self::PlayOnClick(plays) => {
                core.update(|settings| settings.player.play_on_click = plays)
            }
            Self::AskBeforeReplacing(asks) => {
                core.update(|settings| settings.player.ask_before_replacing = asks)
            }
            Self::Discord(plan) => core.update(|settings| settings.discord = plan),
            Self::AutoArm(on) => core.update(|settings| settings.auto_arm.enabled = on),
            Self::AutoArmDelay(secs) => core.update(|settings| settings.auto_arm.delay_secs = secs),
            Self::OnClose(on_close) => core.update(|settings| settings.on_close = on_close),
            Self::Theme(theme) => core.update(|settings| settings.theme = theme),
            Self::Language(language) => core.set_language(language).map(|_| ()),
        }
    }
}

// Each one that is refused is told: the first where it was asked, the others on the status page.
pub fn save_all(choices: &[Choice], core: &AppCore) -> Result<(), Localized> {
    core.all_done(choices.iter().map(|choice| choice.save(core)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    // Unknown until Windows was asked.
    pub autostart: Option<bool>,
    pub sound: bool,
    pub toast: bool,
    pub opening: Opening,
    pub play_on_click: bool,
    pub ask_before_replacing: bool,
    pub discord: DiscordPlan,
    pub auto_arm: AutoArm,
    pub on_close: OnClose,
    pub theme: Theme,
    pub language: LanguageSetting,
}

impl Preferences {
    pub fn saved(core: &AppCore, autostart: Option<bool>) -> Self {
        core.read(|settings| Some(Self::of(settings, autostart)))
            .unwrap_or_else(Self::usual)
    }

    pub fn usual() -> Self {
        Self::of(&Settings::default(), Some(false))
    }

    fn of(settings: &Settings, autostart: Option<bool>) -> Self {
        Self {
            autostart,
            sound: settings.feedback.sound,
            toast: settings.feedback.toast,
            opening: settings.player.opening(),
            play_on_click: settings.player.play_on_click,
            ask_before_replacing: settings.player.ask_before_replacing,
            discord: settings.discord,
            auto_arm: settings.auto_arm,
            on_close: settings.on_close,
            theme: settings.theme,
            language: settings.language,
        }
    }

    pub fn with(mut self, choice: Choice) -> Self {
        match choice {
            Choice::Autostart(enabled) => self.autostart = Some(enabled),
            Choice::Sound(on) => self.sound = on,
            Choice::Toast(on) => self.toast = on,
            Choice::Opening(opening) => self.opening = opening,
            Choice::PlayOnClick(plays) => self.play_on_click = plays,
            Choice::AskBeforeReplacing(asks) => self.ask_before_replacing = asks,
            Choice::Discord(plan) => self.discord = plan,
            Choice::AutoArm(on) => self.auto_arm.enabled = on,
            Choice::AutoArmDelay(secs) => self.auto_arm.delay_secs = secs,
            Choice::OnClose(on_close) => self.on_close = on_close,
            Choice::Theme(theme) => self.theme = theme,
            Choice::Language(language) => self.language = language,
        }
        self
    }
}

pub fn discord_help(language: Language) -> String {
    let limit = |plan| {
        json!(target(
            language,
            CompressOptions::for_discord(plan).target_bytes()
        ))
    };
    let limits = [
        ("free", limit(DiscordPlan::Free)),
        ("basic", limit(DiscordPlan::NitroBasic)),
        ("nitro", limit(DiscordPlan::Nitro)),
    ];
    phrase(language, "settings.playback.discordHelp", &limits)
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
    fn the_help_of_the_discord_plan_gives_the_limits_that_are_used() {
        let help = discord_help(Language::En);
        for limit in ["20 MB without", "50 MB with", "1 GB with"] {
            assert!(help.replace('\u{a0}', " ").contains(limit), "{help}");
        }
    }

    #[test]
    fn every_choice_is_shown_at_once_and_read_back_once_saved() {
        let app = TestApp::with_engine("general-choices");
        let before = Preferences::saved(&app.core, Some(false));
        let choices = [
            Choice::Autostart(true),
            Choice::Sound(!before.sound),
            Choice::Toast(!before.toast),
            Choice::Opening(Opening::FullMix),
            Choice::Opening(Opening::Everything),
            Choice::PlayOnClick(!before.play_on_click),
            Choice::AskBeforeReplacing(false),
            Choice::Discord(DiscordPlan::NitroBasic),
            Choice::Discord(DiscordPlan::Nitro),
            Choice::AutoArm(true),
            Choice::AutoArmDelay(300),
            Choice::OnClose(OnClose::Quit),
            Choice::Theme(Theme::Light),
            Choice::Language(LanguageSetting::En),
            Choice::Language(LanguageSetting::Es),
            Choice::Language(LanguageSetting::ZhCn),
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
            let languages = [system, "Français", "English", "Español", "简体中文"];
            (themes.map(str::to_owned), languages.map(str::to_owned))
        };
        let french = expected(["Système", "Sombre", "Clair"], "Système");
        assert_eq!(names(Language::Fr), french);
        let english = expected(["System", "Dark", "Light"], "System");
        assert_eq!(names(Language::En), english);
        let spanish = expected(["Sistema", "Oscuro", "Claro"], "Sistema");
        assert_eq!(names(Language::Es), spanish);
        let chinese = expected(["跟随系统", "深色", "浅色"], "跟随系统");
        assert_eq!(names(Language::ZhCn), chinese);
    }

    #[test]
    fn a_delay_written_by_hand_keeps_its_place_among_the_others() {
        let said = |saved| {
            let offers = delays(Language::Fr, saved).into_iter();
            offers.map(|offer| offer.text).collect::<Vec<_>>()
        };
        assert_eq!(said(60), ["Aussitôt", "30 s", "1 min", "5 min"]);
        assert_eq!(
            said(90),
            ["Aussitôt", "30 s", "1 min", "1 min 30 s", "5 min"]
        );
    }

    #[test]
    fn the_help_of_the_diagnostic_names_the_file_that_was_saved() {
        let help = |exported| diagnostic_help(Language::Fr, exported);
        assert_eq!(help(Some("a.zip")), "Enregistré : a.zip");
        assert!(help(None).starts_with("Un zip"));
    }
}

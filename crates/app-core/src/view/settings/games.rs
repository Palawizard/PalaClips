use palaclips_engine::EngineConfig;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::events::Localized;
use serde_json::json;

use crate::i18n::{Language, phrase, text};
use crate::view::apps::{OpenApps, matches};
use crate::view::format::read_together;
use crate::view::games::{GameRole, KnownApp, known_apps, role_of, same_exe};

pub const ROLES: [GameRole; 2] = [GameRole::Always, GameRole::Ignored];

pub fn role_key(role: GameRole) -> &'static str {
    match role {
        GameRole::Always => "settings.games.always",
        GameRole::Ignored => "settings.games.ignored",
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Lists {
    pub listed: Vec<(KnownApp, GameRole)>,
    pub others: Vec<KnownApp>,
}

impl Lists {
    pub fn of(config: &EngineConfig, apps: &OpenApps, search: &str) -> Self {
        let games = &config.games;
        let named: Vec<String> = games.always.iter().chain(&games.ignored).cloned().collect();
        let mut known = known_apps(
            &config.storage.game_names,
            apps.sessions.items(),
            apps.windows.items(),
            &named,
        );
        known.sort_by_key(|app| (app.name.to_lowercase(), app.exe.to_lowercase()));
        let mut lists = Self::default();
        for app in known {
            match role_of(games, &app.exe) {
                Some(role) => lists.listed.push((app, role)),
                None if matches(search, &app.name, &app.exe) => lists.others.push(app),
                None => {}
            }
        }
        lists
    }

    pub fn apps(&self) -> impl Iterator<Item = &KnownApp> {
        let listed = self.listed.iter().map(|(app, _)| app);
        listed.chain(&self.others)
    }

    pub fn shows(&self, exe: &str) -> bool {
        self.apps().any(|app| same_exe(&app.exe, exe))
    }

    pub fn already_listed(&self, exe: &str) -> Option<Localized> {
        let mut listed = self.listed.iter();
        let (app, _) = listed.find(|(app, _)| same_exe(&app.exe, exe))?;
        Some(Localized::new("app_already_listed").with("name", &*app.name))
    }
}

pub fn help_text(language: Language, capture: &CaptureTarget) -> String {
    let key = match capture {
        CaptureTarget::Window { .. } => "settings.games.windowCapture",
        _ => "settings.games.help",
    };
    text(language, key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLabels {
    pub app: String,
    pub role: String,
    pub remove: String,
    pub mark: String,
    pub ignore: String,
}

pub fn labels(language: Language, app: &KnownApp) -> AppLabels {
    let said = |key| {
        let key = format!("settings.games.{key}");
        phrase(language, &key, &[("name", json!(app.name))])
    };
    AppLabels {
        app: read_together(language, &[&app.name, &app.exe]),
        role: said("roleOf"),
        remove: said("remove"),
        mark: said("markGameNamed"),
        ignore: said("ignoreNamed"),
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::sources::AppSession;

    use super::*;

    fn session(name: &str) -> AppSession {
        AppSession {
            exe_name: format!("{name}.exe"),
            app_name: name.into(),
            process_id: 7,
            peak: 0.0,
        }
    }

    fn config() -> EngineConfig {
        let mut config = EngineConfig::default();
        config.games.always = vec!["zelda.exe".into()];
        config.games.ignored = vec!["Browser.exe".into()];
        let names = [("zelda.exe", "Zelda"), ("old.exe", "An old game")];
        let names = names.map(|(exe, name)| (exe.to_owned(), name.to_owned()));
        config.storage.game_names = names.into();
        config
    }

    fn names<'a>(apps: impl IntoIterator<Item = &'a KnownApp>) -> Vec<&'a str> {
        apps.into_iter().map(|app| &*app.name).collect()
    }

    #[test]
    fn the_applications_are_sorted_by_name_and_only_the_others_are_searched() {
        let mut apps = OpenApps::default();
        let open = ["notes", "browser", "Mail"].map(session);
        apps.sessions.answered(Ok(open.into()));
        let lists = |search| Lists::of(&config(), &apps, search);
        let all = lists("");
        let roles: Vec<_> = all.listed.iter().map(|(_, role)| *role).collect();
        assert_eq!(roles, [GameRole::Ignored, GameRole::Always]);
        assert_eq!(
            names(all.apps()),
            ["browser", "Zelda", "An old game", "Mail", "notes"]
        );
        let found = lists("mai");
        assert_eq!(found.listed, all.listed);
        assert_eq!(names(&found.others), ["Mail"]);
        assert!(all.shows("NOTES.exe") && !found.shows("NOTES.exe"));
    }

    #[test]
    fn an_application_that_is_listed_already_is_told_by_its_name() {
        let lists = Lists::of(&config(), &OpenApps::default(), "");
        let refusal = lists.already_listed("ZELDA.exe").expect("refusal");
        let said = crate::view::alerts::message(Language::Fr, &refusal);
        assert_eq!(said, "« Zelda » est déjà dans la liste.");
        assert_eq!(lists.already_listed("old.exe"), None);
    }

    #[test]
    fn the_help_depends_on_what_is_captured() {
        let window = CaptureTarget::Window {
            exe_name: "a.exe".into(),
            title_hint: None,
        };
        let help = |capture: &CaptureTarget| help_text(Language::En, capture);
        assert!(help(&window).starts_with("You're capturing a window"));
        assert!(help(&config().capture).starts_with("PalaClips treats"));
    }
}

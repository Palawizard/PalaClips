use palaclips_app_core::system::PickedApp;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::{CaptureTarget, GameSettings};
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::Localized;
use palaclips_engine::sources::AppSession;
use slint::platform::Key;
use slint::private_unstable_api::re_exports::AccessibilityAction;

use super::*;
use crate::desktop::icons_asked;
use crate::dialogs::{PICKED, REFUSED};
use crate::testing::{has_focus, is_whole, session, window_of};
use crate::ui::{GamesSettings, Status};

fn sorted(always: &[&str], ignored: &[&str]) -> GameSettings {
    let owned = |list: &[&str]| list.iter().map(|exe| (*exe).to_owned()).collect();
    GameSettings {
        always: owned(always),
        ignored: owned(ignored),
    }
}

fn app_with(name: &str, games: GameSettings) -> TestApp {
    let app = TestApp::with_engine(name);
    let saved = app.core.update(|settings| settings.engine.games = games);
    saved.expect("saved");
    app
}

fn browse(opened: &Opened, picked: Option<&str>) {
    PICKED.set(picked.map(Into::into));
    opened.click_on(AccessibleRole::Button, "Parcourir");
    opened.work_done();
}

impl Opened {
    fn on_games(app: &TestApp, sessions: &[AppSession], windows: &[TargetInfo]) -> Self {
        let opened = Self::on_settings(app, Section::Games);
        opened.list_apps(Ok(sessions.to_vec()), Ok(windows.to_vec()));
        opened
    }

    fn list_apps(
        &self,
        sessions: Result<Vec<AppSession>, Localized>,
        windows: Result<Vec<TargetInfo>, Localized>,
    ) {
        self.page
            .settings()
            .games()
            .apps_listed((sessions, windows));
        self.settle();
    }

    fn games_shown(&self) -> GamesSettings<'_> {
        GamesSettings::get(self.page.ui())
    }

    fn listed(&self) -> Vec<String> {
        let listed = self.games_shown().get_listed();
        listed.iter().map(|app| app.name.into()).collect()
    }

    fn not_listed(&self) -> Vec<String> {
        let others = self.games_shown().get_others();
        others.iter().map(|app| app.name.into()).collect()
    }
}

#[test]
fn an_application_becomes_a_game_then_is_ignored_then_leaves_the_list() {
    let app = app_with("games-roles", GameSettings::default());
    let opened = Opened::on_games(&app, &[session("Zelda", 0.0)], &[window_of("Notes", 8)]);
    assert_eq!(opened.not_listed(), ["Notes", "Zelda"]);
    opened.click_on(AccessibleRole::Button, "C'est un jeu : Zelda");
    opened.work_done();
    assert_eq!(app.core.config().games, sorted(&["Zelda.exe"], &[]));
    assert_eq!(
        (opened.listed(), opened.not_listed()),
        (vec!["Zelda".into()], vec!["Notes".into()])
    );
    opened.assert_focus(AccessibleRole::RadioButton, "Jeu");
    opened.press(Key::RightArrow);
    opened.work_done();
    assert_eq!(app.core.config().games, sorted(&[], &["Zelda.exe"]));
    opened.assert_focus(AccessibleRole::RadioButton, "Ignorée");
    opened.click_on(AccessibleRole::Button, "Retirer Zelda");
    opened.work_done();
    assert_eq!(app.core.config().games, GameSettings::default());
    opened.assert_focus(AccessibleRole::Button, "C'est un jeu : Zelda");
    opened.click_on(AccessibleRole::Button, "Ignorer Notes");
    opened.work_done();
    assert_eq!(app.core.config().games, sorted(&[], &["Notes.exe"]));
    opened.assert_focus(AccessibleRole::RadioButton, "Ignorée");
}

#[test]
fn the_application_that_changes_list_stays_in_view() {
    let app = app_with("games-many", GameSettings::default());
    let many: Vec<_> = (10..40).map(|n| session(&format!("App{n}"), 0.0)).collect();
    let opened = Opened::on_games(&app, &many, &[]);
    opened.resize(900, 600);
    for name in ["App39", "App10", "App25"] {
        // A screen reader can press a button that is far down the list.
        let ignore = opened.item(AccessibleRole::Button, &format!("Ignorer {name}"));
        ignore.accessible_action(&AccessibilityAction::Default);
        opened.work_done();
        let group = opened.item(AccessibleRole::RadioGroup, name);
        assert!(is_whole(opened.window(), &group), "{name}");
        opened.click_on(AccessibleRole::Button, &format!("Retirer {name}"));
        opened.work_done();
        let button = opened.item(AccessibleRole::Button, &format!("C'est un jeu : {name}"));
        assert!(has_focus(opened.window(), &button), "{name}");
        assert!(is_whole(opened.window(), &button), "{name}");
    }
}

#[test]
fn a_closed_application_that_is_removed_leaves_the_focus_to_the_list() {
    let app = app_with("games-closed", sorted(&["Old.exe", "Zelda.exe"], &[]));
    let opened = Opened::on_games(&app, &[], &[]);
    assert_eq!(opened.listed(), ["Old", "Zelda"]);
    opened.click_on(AccessibleRole::Button, "Retirer Old");
    opened.work_done();
    assert_eq!(
        (opened.listed(), opened.not_listed()),
        (vec!["Zelda".into()], vec![])
    );
    assert_eq!(opened.games_shown().get_moved(), "");
    opened.press(Key::Tab);
    opened.assert_focus(AccessibleRole::RadioButton, "Jeu");
}

#[test]
fn the_list_of_a_running_replay_waits_for_apply() {
    let app = app_with("games-draft", GameSettings::default());
    let opened = Opened::on_games(&app, &[session("Zelda", 0.0)], &[]);
    opened.believe_armed();
    opened.click_on(AccessibleRole::Button, "C'est un jeu : Zelda");
    opened.work_done();
    assert_eq!(opened.listed(), ["Zelda"]);
    assert_eq!(app.core.config().games, GameSettings::default());
    opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
    opened.work_done();
    assert!(opened.listed().is_empty());
    assert_eq!(opened.not_listed(), ["Zelda"]);
}

#[test]
fn only_the_applications_that_are_not_listed_are_searched() {
    let app = app_with("games-search", sorted(&["Zelda.exe"], &[]));
    let open = [session("Discord", 0.0), session("Zoom", 0.0)];
    let opened = Opened::on_games(&app, &open, &[]);
    let search = opened.item(AccessibleRole::TextInput, "Rechercher");
    let write = |text: &str| {
        search.accessible_action(&AccessibilityAction::SetValue(text.into()));
        opened.settle();
        (opened.listed().len(), opened.not_listed().len())
    };
    assert_eq!(write("disc"), (1, 1));
    assert_eq!(opened.games_shown().get_nothing(), "");
    assert_eq!(write("rien"), (1, 0));
    assert_eq!(
        opened.games_shown().get_nothing(),
        "Aucune appli ne correspond."
    );
    opened.choose_section(Section::General);
    opened.choose_section(Section::Games);
    assert_eq!(opened.games_shown().get_search(), "");
}

#[test]
fn a_chosen_file_is_a_game_unless_it_is_listed_already() {
    let app = app_with("games-browse", GameSettings::default());
    let opened = Opened::on_games(&app, &[], &[]);
    browse(&opened, Some("C:/Games/Zelda.exe"));
    opened.work_done();
    assert_eq!(app.core.config().games, sorted(&["Zelda.exe"], &[]));
    opened.assert_focus(AccessibleRole::RadioButton, "Jeu");
    browse(&opened, Some("C:/Games/zelda.exe"));
    let error = || opened.games_shown().get_browse_error();
    assert!(error().ends_with("est déjà dans la liste."), "{}", error());
    browse(&opened, None);
    assert_eq!(error(), "");
    REFUSED.set(Some(Localized::new("internal_error")));
    browse(&opened, None);
    assert_ne!(error(), "");
    assert_eq!(app.core.config().games, sorted(&["Zelda.exe"], &[]));
}

#[test]
fn a_file_that_is_refused_is_told_where_the_user_went() {
    let app = app_with("games-browse-away", sorted(&["Zelda.exe"], &[]));
    let opened = Opened::on_games(&app, &[], &[]);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    let zelda = PickedApp {
        exe_name: "Zelda.exe".into(),
        app_name: "Zelda".into(),
    };
    let games = opened.page.settings().games();
    games.picked(&opened.page, Ok(zelda));
    let notice = Status::get(opened.page.ui()).get_notice();
    assert!(notice.ends_with("est déjà dans la liste."), "{notice}");
}

#[test]
fn a_list_that_windows_refuses_is_told_and_does_not_look_empty() {
    let app = app_with("games-refused", GameSettings::default());
    let opened = Opened::on_games(&app, &[], &[]);
    assert_eq!(
        opened.games_shown().get_nothing(),
        "Aucune autre appli ouverte."
    );
    let refused = || Localized::new("internal_error");
    opened.list_apps(Err(refused()), Ok(vec![window_of("Notes", 8)]));
    assert_eq!(opened.not_listed(), ["Notes"]);
    assert_ne!(opened.games_shown().get_apps_error(), "");
    opened.list_apps(Ok(Vec::new()), Err(refused()));
    assert_ne!(opened.games_shown().get_apps_error(), "");
    opened.list_apps(Ok(Vec::new()), Ok(Vec::new()));
    assert_eq!(opened.games_shown().get_apps_error(), "");
}

#[test]
fn the_applications_are_read_again_when_the_window_comes_back() {
    let app = app_with("games-focus", GameSettings::default());
    let opened = Opened::on_games(&app, &[session("Zelda", 0.0)], &[]);
    let come_back = || {
        crate::window::follow_rate(&opened.page, LevelRate::Background);
        crate::window::follow_rate(&opened.page, LevelRate::Focused);
        opened.work_done();
    };
    opened.choose_section(Section::General);
    come_back();
    assert_eq!(opened.not_listed(), ["Zelda"]);
    opened.choose_section(Section::Games);
    opened.work_done();
    assert!(opened.not_listed().is_empty());
    opened.list_apps(Ok(vec![session("Zelda", 0.0)]), Ok(Vec::new()));
    come_back();
    assert!(opened.not_listed().is_empty());
}

#[test]
fn a_captured_window_changes_the_help() {
    let app = app_with("games-help", GameSettings::default());
    let opened = Opened::on_games(&app, &[], &[]);
    let help = || opened.games_shown().get_help();
    assert!(help().starts_with("PalaClips prend pour un jeu"));
    opened.page.settings().draft().edit(|config| {
        config.capture = CaptureTarget::Window {
            exe_name: "Zelda.exe".into(),
            title_hint: None,
        };
    });
    opened.settle();
    assert!(help().starts_with("Tu captures une fenêtre"));
}

#[test]
fn an_icon_shows_as_soon_as_it_is_read() {
    let app = app_with("games-icons", GameSettings::default());
    let zelda = AppSession {
        process_id: 70_001,
        ..session("Zelda", 0.0)
    };
    let opened = Opened::on_games(&app, &[zelda], &[]);
    opened.work_done();
    assert_eq!(icons_asked(70_001..=70_001), [70_001]);
    let pixels = slint::SharedPixelBuffer::clone_from_slice(&[255; 16], 2, 2);
    opened.page.icon_read("zelda.exe".into(), Some(pixels));
    let others = opened.games_shown().get_others();
    assert_eq!(others.row_data(0).expect("app").picture.size().width, 2);
}

// Long enough to scroll in the smallest window.
fn long_lists(app: &TestApp) -> Opened {
    let open: Vec<_> = (0..6).map(|n| session(&format!("App{n}"), 0.0)).collect();
    let opened = Opened::on_games(app, &open, &[]);
    opened.resize(900, 600);
    opened
}

#[test]
fn every_control_of_the_games_can_be_reached() {
    let app = app_with("games-reach", sorted(&["Zelda.exe"], &["Browser.exe"]));
    let opened = long_lists(&app);
    assert!(opened.reach_every_control() > 25);
    opened.assert_every_language_fits(&app);
}

#[test]
fn a_message_between_the_two_lists_cuts_no_control() {
    let app = app_with("games-reach-error", sorted(&["Zelda.exe"], &[]));
    let opened = long_lists(&app);
    browse(&opened, Some("C:/Games/zelda.exe"));
    assert_ne!(opened.games_shown().get_browse_error(), "");
    opened.reach_every_control();
}

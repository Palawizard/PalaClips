use std::path::PathBuf;

use palaclips_app_core::hotkeys::Hotkeys;
use palaclips_app_core::i18n::{LanguageSetting, text};
use palaclips_app_core::settings::{OnClose, Opening, Theme};
use palaclips_engine::events::Localized;
use slint::language::ColorScheme;
use slint::platform::Key;

use super::*;
use crate::dialogs::{PICKED, REFUSED};
use crate::ui::{GeneralSettings, Palette};

fn checked(opened: &Opened, name: &str) -> bool {
    let switch = opened.item(AccessibleRole::Switch, name);
    is(&switch, AccessibleStringProperty::Checked)
}

// A reset gives back the language of Windows, which is the one of the machine of the test.
fn said(app: &TestApp, key: &str) -> String {
    text(app.core.language(), &format!("settings.general.{key}"))
}

fn chosen(opened: &Opened, group: &str) -> String {
    let group = opened.item(AccessibleRole::RadioGroup, group);
    let choices = crate::testing::read_below(&group).into_iter();
    let mut chosen = choices.filter(|choice| is(choice, AccessibleStringProperty::Checked));
    chosen
        .next()
        .map(|choice| label(&choice))
        .unwrap_or_default()
}

#[test]
fn every_switch_of_the_general_section_is_saved_at_once() {
    let app = TestApp::with_engine("general-switches");
    let opened = Opened::on_settings(&app, Section::General);
    let core = &app.core;
    type Read<'a> = Box<dyn Fn() -> bool + 'a>;
    let switches: [(&str, Read); 6] = [
        (
            "Démarrer avec Windows",
            Box::new(|| core.autostart().expect("autostart")),
        ),
        (
            "Armer le replay",
            Box::new(|| core.config().replay.arm_on_startup),
        ),
        ("Son de confirmation", Box::new(|| core.feedback().sound)),
        ("Notification", Box::new(|| core.feedback().toast)),
        ("Lire un clip", Box::new(|| core.player().play_on_click)),
        (
            "Demander avant de remplacer un clip",
            Box::new(|| core.player().ask_before_replacing),
        ),
    ];
    for (name, saved) in switches {
        for _ in 0..2 {
            let before = saved();
            assert_eq!(checked(&opened, name), before, "{name}");
            opened.click_on(AccessibleRole::Switch, name);
            assert_eq!(checked(&opened, name), !before, "{name}");
            opened.work_done();
            assert_eq!(saved(), !before, "{name}");
            assert_eq!(checked(&opened, name), !before, "{name}");
        }
    }
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn one_click_plays_a_clip_as_soon_as_it_is_chosen() {
    let app = TestApp::new("general-one-click");
    let opened = Opened::on_settings(&app, Section::General);
    let shell = Shell::get(opened.page.ui());
    let shown = || (shell.get_play_on_click(), shell.get_clip_hint());
    let (plays, two_clicks) = shown();
    assert!(!plays);
    opened.click_on(AccessibleRole::Switch, "Lire un clip");
    opened.work_done();
    let (plays, one_click) = shown();
    assert!(plays);
    assert_ne!(one_click, two_clicks);
}

#[test]
fn arming_with_a_game_shows_its_delay_and_saves_both() {
    let app = TestApp::new("general-auto-arm");
    let opened = Opened::on_settings(&app, Section::General);
    let delay = "Désarmer après";
    let offered = || {
        let groups = opened.items(AccessibleRole::RadioGroup);
        groups.iter().any(|group| label(group).starts_with(delay))
    };
    assert!(!offered());
    opened.click_on(AccessibleRole::Switch, "Armer quand un jeu");
    opened.work_done();
    assert!(app.core.auto_arm().enabled);
    assert_eq!(chosen(&opened, delay), "1 min");
    opened.click_on(AccessibleRole::RadioButton, "5 min");
    opened.work_done();
    assert_eq!(app.core.auto_arm().delay_secs, 300);
    opened.click_on(AccessibleRole::Switch, "Armer quand un jeu");
    opened.work_done();
    assert!(!offered());
    assert!(!app.core.auto_arm().enabled);
}

#[test]
fn what_the_cross_does_is_chosen_and_saved() {
    let app = TestApp::new("general-closing");
    let opened = Opened::on_settings(&app, Section::General);
    let group = "À la fermeture";
    assert_eq!(chosen(&opened, group), "Garder en arrière-plan");
    opened.click_on(AccessibleRole::RadioButton, "Quitter");
    opened.work_done();
    assert_eq!(chosen(&opened, group), "Quitter");
    assert_eq!(app.core.on_close(), OnClose::Quit);
}

#[test]
fn a_refused_choice_goes_back_to_what_is_saved_and_says_why() {
    let app = TestApp::new("general-refused");
    let opened = Opened::on_settings(&app, Section::General);
    app.shell.break_autostart();
    opened.click_on(AccessibleRole::Switch, "Démarrer avec Windows");
    assert!(checked(&opened, "Démarrer avec Windows"));
    opened.work_done();
    assert!(!checked(&opened, "Démarrer avec Windows"));
    assert_ne!(opened.footer().get_error(), "");
    opened.click_on(AccessibleRole::Switch, "Son de confirmation");
    opened.work_done();
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn the_start_with_windows_has_no_switch_while_windows_does_not_answer() {
    let app = TestApp::new("general-autostart");
    app.shell.break_autostart();
    let opened = Opened::on_settings(&app, Section::General);
    let switches = opened.items(AccessibleRole::Switch);
    assert!(switches.iter().all(|item| !label(item).contains("Windows")));
    assert_eq!(switches.len(), 6);
    assert_ne!(opened.footer().get_error(), "");
}

#[test]
fn a_language_is_chosen_without_a_restart() {
    let app = TestApp::with_engine("general-language");
    let opened = Opened::on_settings(&app, Section::General);
    opened.click_on(AccessibleRole::RadioButton, "English");
    opened.work_done();
    assert_eq!(app.core.language_setting(), LanguageSetting::En);
    assert_eq!(chosen(&opened, "Language"), "English");
    assert_eq!(chosen(&opened, "Theme"), "System");
    opened.assert_focus(AccessibleRole::RadioButton, "English");
    opened.item(AccessibleRole::ListItem, "Hotkeys");
    opened.item(AccessibleRole::Switch, "Start with Windows");
    opened.press(Key::LeftArrow);
    opened.work_done();
    assert_eq!(app.core.language_setting(), LanguageSetting::Fr);
    assert_eq!(chosen(&opened, "Langue"), "Français");
    opened.click_on(AccessibleRole::RadioButton, "简体中文");
    opened.work_done();
    assert_eq!(app.core.language_setting(), LanguageSetting::ZhCn);
    assert_eq!(chosen(&opened, "语言"), "简体中文");
    assert_eq!(chosen(&opened, "主题"), "跟随系统");
    opened.assert_focus(AccessibleRole::RadioButton, "简体中文");
    opened.item(AccessibleRole::ListItem, "快捷键");
    opened.item(AccessibleRole::Switch, "开机时启动");
}

#[test]
fn what_a_clip_opens_with_is_saved_as_soon_as_it_is_chosen() {
    let app = TestApp::new("general-opening");
    let opened = Opened::on_settings(&app, Section::General);
    let group = "Son à l'ouverture d'un clip";
    assert_eq!(chosen(&opened, group), "Pistes séparées");
    for (name, opening) in [
        ("Mix complet seul", Opening::FullMix),
        ("Tout", Opening::Everything),
        ("Pistes séparées", Opening::Separate),
    ] {
        opened.click_on(AccessibleRole::RadioButton, name);
        opened.work_done();
        assert_eq!(app.core.player().opening(), opening);
        assert_eq!(chosen(&opened, group), name);
    }
}

#[test]
fn a_theme_is_shown_as_soon_as_it_is_chosen() {
    let app = TestApp::new("general-theme");
    let opened = Opened::on_settings(&app, Section::General);
    crate::desktop::LIGHT_APPS.set(true);
    let scheme = || Palette::get(opened.page.ui()).get_color_scheme();
    for (name, theme, expected) in [
        ("Clair", Theme::Light, ColorScheme::Light),
        ("Sombre", Theme::Dark, ColorScheme::Dark),
    ] {
        opened.click_on(AccessibleRole::RadioButton, name);
        assert_eq!(scheme(), expected);
        opened.work_done();
        assert_eq!((app.core.theme(), scheme()), (theme, expected));
        assert_eq!(chosen(&opened, "Thème"), name);
    }
    GeneralSettings::get(opened.page.ui()).invoke_choose_theme(0);
    opened.work_done();
    assert_eq!(app.core.theme(), Theme::System);
    assert_eq!(scheme(), ColorScheme::Light);
}

#[test]
fn a_diagnostic_is_written_where_the_user_asks() {
    let app = TestApp::new("general-diagnostic");
    let opened = Opened::on_settings(&app, Section::General);
    opened.resize(1180, 1000);
    let help = || GeneralSettings::get(opened.page.ui()).get_diagnostic_help();
    let buttons = |start: &str| {
        let buttons = opened.items(AccessibleRole::Button).into_iter();
        buttons
            .filter(|item| label(item).starts_with(start))
            .count()
    };
    let folder: PathBuf = app.dir.join("diagnostic");
    std::fs::create_dir_all(&folder).expect("folder");
    let written = || std::fs::read_dir(&folder).expect("folder").count();

    opened.click_on(AccessibleRole::Button, "Exporter");
    opened.work_done();
    assert_eq!((written(), buttons("Ouvrir le zip")), (0, 0), "given up");
    assert!(is_enabled(&opened.item(AccessibleRole::Button, "Exporter")));

    PICKED.set(Some(folder.clone()));
    opened.click_on(AccessibleRole::Button, "Exporter");
    assert!(!is_enabled(
        &opened.item(AccessibleRole::Button, "Exporter")
    ));
    opened.work_done();
    assert_eq!((written(), buttons("Ouvrir le zip")), (1, 1));
    assert!(help().starts_with("Enregistré : PalaClips-diagnostic-"));
    opened.assert_focus(AccessibleRole::Button, "Exporter");

    opened.choose_section(Section::Storage);
    opened.choose_section(Section::General);
    opened.work_done();
    assert!(help().starts_with("Un zip"));
}

#[test]
fn a_diagnostic_that_cannot_be_written_says_why() {
    let app = TestApp::new("general-diagnostic-refused");
    let opened = Opened::on_settings(&app, Section::General);
    opened.resize(1180, 1000);
    let export = |opened: &Opened| {
        opened.click_on(AccessibleRole::Button, "Exporter");
        opened.work_done();
        let again = opened.item(AccessibleRole::Button, "Exporter");
        assert!(is_enabled(&again));
        opened.footer().get_error()
    };
    PICKED.set(Some(app.dir.join("absent").join("folder")));
    assert_ne!(export(&opened), "");
    REFUSED.set(Some(Localized::new("internal_error")));
    assert_ne!(export(&opened), "");
    assert_eq!(export(&opened), "");
}

#[test]
fn a_reset_is_confirmed_and_the_focus_never_gets_lost() {
    let app = TestApp::with_engine("general-reset");
    let opened = Opened::on_settings(&app, Section::General);
    opened.show_the_whole_section();
    let change = app.core.update(|settings| {
        settings.theme = Theme::Light;
        settings.feedback.sound = false;
    });
    change.expect("changed");
    for leaving in [Key::Return, Key::Escape] {
        opened.click_on(AccessibleRole::Button, "Réinitialiser…");
        opened.assert_focus(AccessibleRole::Button, "Annuler");
        opened.press(leaving);
        opened.assert_focus(AccessibleRole::Button, "Réinitialiser…");
        opened.work_done();
        assert_eq!(app.core.theme(), Theme::Light);
    }
    opened.click_on(AccessibleRole::Button, "Réinitialiser…");
    opened.click_on(AccessibleRole::Button, "Réinitialiser");
    opened.assert_focus(AccessibleRole::Button, "Réinitialiser…");
    opened.work_done();
    assert_eq!(app.core.theme(), Theme::System);
    assert!(app.core.feedback().sound);
    assert_eq!(app.core.language_setting(), LanguageSetting::System);
    assert!(checked(&opened, &said(&app, "sound")));
    let system = said(&app, "themes.system");
    assert_eq!(chosen(&opened, &said(&app, "theme")), system);
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn a_reset_that_fails_in_part_shows_what_it_changed() {
    let app = TestApp::with_engine("general-reset-part");
    let kept = Hotkeys {
        save_replay: Some("Ctrl+Shift+S".to_owned()),
        ..Hotkeys::default()
    };
    app.core.set_hotkeys(&kept).expect("hotkeys");
    app.core.set_autostart(true).expect("autostart");
    app.shell.take_shortcut("Alt+F10");
    let opened = Opened::on_settings(&app, Section::General);
    opened.show_the_whole_section();
    assert!(checked(&opened, "Démarrer avec Windows"));
    opened.click_on(AccessibleRole::Button, "Réinitialiser…");
    opened.click_on(AccessibleRole::Button, "Réinitialiser");
    opened.work_done();
    assert_ne!(opened.footer().get_error(), "");
    // The end of the reset asks Windows again.
    opened.work_done();
    assert!(!checked(&opened, &said(&app, "autostart")));
}

#[test]
fn every_control_of_the_general_section_can_be_reached() {
    let app = TestApp::new("general-reach");
    let opened = Opened::on_settings(&app, Section::General);
    opened.resize(900, 600);
    assert!(opened.reach_every_control() >= 25);
}

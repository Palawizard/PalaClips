use palaclips_app_core::hotkeys::Hotkeys;
use palaclips_app_core::settings::{Opening, Theme};
use palaclips_engine::config::OutputResolution;
use slint::platform::Key;

use super::*;
use crate::ui::PlaybackSettings;

const OPEN: &str = "Valeurs par défaut…";

impl Opened {
    fn offers(&self, name: &str) -> bool {
        let buttons = self.items(AccessibleRole::Button);
        buttons.iter().any(|button| label(button) == name)
    }

    fn restore_the_section(&self) {
        self.click_on(AccessibleRole::Button, OPEN);
        self.click_on(AccessibleRole::Button, "Rétablir");
        self.work_done();
    }
}

fn all_changed(app: &TestApp) {
    let changed = app.core.update(|settings| {
        settings.engine.replay.duration_secs = 120;
        settings.engine.video.codec = palaclips_engine::config::VideoCodec::Hevc;
        settings.engine.games.always = vec!["game.exe".into()];
        settings.engine.storage.quota_gb = Some(500);
        settings.player.open_with(Opening::Everything);
        settings.theme = Theme::Light;
    });
    changed.expect("changed");
    let hotkeys = Hotkeys {
        save_replay: Some("Ctrl+Shift+S".into()),
        ..Hotkeys::default()
    };
    app.core.set_hotkeys(&hotkeys).expect("hotkeys");
}

#[test]
fn a_section_goes_back_to_its_defaults_once_confirmed_and_the_others_stay() {
    let app = TestApp::with_engine("defaults-each");
    app.use_software_encoders();
    all_changed(&app);
    let opened = Opened::on_settings(&app, Section::Replay);
    for (place, section) in Section::ALL.into_iter().enumerate() {
        opened.choose_section(section);
        opened.work_done();
        assert!(opened.offers(OPEN), "{section:?}");
        opened.restore_the_section();
        assert!(!opened.offers(OPEN), "{section:?}");
        assert!(!opened.offers("Rétablir"), "{section:?}");
        assert_eq!(opened.footer().get_error(), "", "{section:?}");
        let selected = Settings::get(opened.page.ui()).get_part_name();
        assert_eq!(selected, section.name_key());
        if let Some(next) = Section::ALL.get(place + 1) {
            opened.choose_section(*next);
            opened.work_done();
            assert!(opened.offers(OPEN), "{next:?} after {section:?}");
        }
    }
    let config = app.core.config();
    assert_eq!(config.replay.duration_secs, 60);
    assert!(config.games.always.is_empty());
    assert_eq!(config.storage, Default::default());
    assert_eq!(app.core.player().opening(), Opening::Separate);
    assert_eq!(app.core.theme(), Theme::System);
    assert_eq!(app.core.hotkeys(), Hotkeys::default());
}

#[test]
fn the_question_can_be_given_up_and_does_not_follow_to_another_section() {
    let app = TestApp::with_engine("defaults-question");
    all_changed(&app);
    let opened = Opened::on_settings(&app, Section::Replay);
    for leaving in [Key::Return, Key::Escape] {
        opened.click_on(AccessibleRole::Button, OPEN);
        opened.assert_focus(AccessibleRole::Button, "Annuler");
        opened.press(leaving);
        opened.assert_focus(AccessibleRole::Button, OPEN);
    }
    opened.click_on(AccessibleRole::Button, OPEN);
    opened.choose_section(Section::Games);
    assert!(!opened.offers("Rétablir"));
    opened.work_done();
    assert_eq!(app.core.config().replay.duration_secs, 120);
}

#[test]
fn the_focus_goes_to_the_list_of_the_sections_with_the_button() {
    let app = TestApp::with_engine("defaults-focus");
    all_changed(&app);
    let opened = Opened::on_settings(&app, Section::Hotkeys);
    opened.restore_the_section();
    opened.assert_focus(AccessibleRole::ListItem, "Raccourcis");
}

#[test]
fn a_restored_section_waits_for_apply_while_the_replay_is_armed() {
    let app = TestApp::with_engine("defaults-armed");
    all_changed(&app);
    let opened = Opened::on_settings(&app, Section::Games);
    opened.believe_armed();
    opened.restore_the_section();
    assert_eq!(app.core.config().games.always, ["game.exe"]);
    assert_ne!(opened.footer().get_warning(), "");
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    assert!(app.core.config().games.always.is_empty());
}

#[test]
fn a_shortcut_that_is_taken_keeps_the_others_and_says_why() {
    let app = TestApp::with_engine("defaults-taken");
    all_changed(&app);
    app.shell.take_shortcut("Alt+F10");
    let opened = Opened::on_settings(&app, Section::Hotkeys);
    opened.restore_the_section();
    let saved = app.core.hotkeys().save_replay;
    assert_eq!(saved.as_deref(), Some("Ctrl+Shift+S"));
    assert!(opened.footer().get_error().contains("Alt+F10"));
    assert!(opened.offers(OPEN));
    app.shell.give_back_shortcuts();
    opened.restore_the_section();
    assert_eq!(app.core.hotkeys(), Hotkeys::default());
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn a_question_with_nothing_left_to_restore_closes() {
    let app = TestApp::with_engine("defaults-by-hand");
    let opened = Opened::on_settings(&app, Section::Playback);
    let ask = |opened: &Opened, asks| {
        let shown = PlaybackSettings::get(opened.page.ui());
        shown.invoke_set_ask_before_replacing(asks);
        opened.work_done();
    };
    ask(&opened, false);
    opened.click_on(AccessibleRole::Button, OPEN);
    ask(&opened, true);
    assert!(!opened.offers("Rétablir") && !opened.offers(OPEN));
    ask(&opened, false);
    assert!(opened.offers(OPEN) && !opened.offers("Rétablir"));
}

#[test]
fn the_defaults_of_a_processor_are_those_it_can_follow() {
    let app = TestApp::with_engine("defaults-processor");
    app.use_software_encoders();
    let change = app.core.update(|settings| {
        settings.engine.video.fps = 30;
        settings.engine.video.resolution = OutputResolution::Height { height: 1080 };
        settings.engine.replay.duration_secs = 120;
    });
    change.expect("changed");
    let opened = Opened::on_settings(&app, Section::Replay);
    opened.work_done();
    opened.believe_the_screen(&app.core.config());
    opened.restore_the_section();
    let config = app.core.config();
    assert_eq!((config.replay.duration_secs, config.video.fps), (60, 30));
    opened.believe_the_screen(&config);
    assert!(!opened.offers(OPEN));
}

#[test]
fn a_preference_that_is_refused_is_still_told_once_the_config_is_saved() {
    let app = TestApp::with_engine("defaults-refused");
    app.core.set_autostart(true).expect("autostart");
    let opened = Opened::on_settings(&app, Section::General);
    app.shell.break_autostart();
    opened.restore_the_section();
    assert!(app.core.config().replay.arm_on_startup, "saved");
    assert_ne!(opened.footer().get_error(), "");
}

#[test]
fn the_question_is_whole_and_reached_in_every_language_and_in_a_small_window() {
    let app = TestApp::with_engine("defaults-small");
    all_changed(&app);
    let opened = Opened::on_settings(&app, Section::Games);
    opened.resize(900, 600);
    for section in [Section::Games, Section::Storage, Section::Playback] {
        opened.choose_section(section);
        opened.work_done();
        opened.click_on(AccessibleRole::Button, OPEN);
        opened.settle();
        assert!(opened.offers("Rétablir"), "{section:?}");
        opened.press(Key::Home);
        assert!(opened.reach_every_control() >= 8, "{section:?}");
        opened.assert_every_language_fits(&app);
        opened.click_on(AccessibleRole::Button, "Annuler");
    }
}

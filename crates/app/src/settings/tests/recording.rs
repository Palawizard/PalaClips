use palaclips_engine::config::{RecordSplit, RecordVideo};
use slint::platform::Key;

use super::*;
use crate::ui::RecordingSettings;

#[test]
fn the_recording_section_saves_what_is_chosen_at_once() {
    let app = TestApp::with_engine("recording-section");
    let opened = Opened::on_settings(&app, Section::Recording);
    let record = || app.core.config().record;
    opened.click_on(AccessibleRole::Switch, "Commencer par le replay");
    opened.work_done();
    assert!(record().include_replay);
    opened.click_on(AccessibleRole::RadioButton, "Par durée");
    opened.work_done();
    assert_eq!(record().split, RecordSplit::Duration { minutes: 30 });
    opened.click_on(AccessibleRole::Spinbox, "Durée de chaque fichier");
    opened.hold(&[Key::Control], "a");
    opened.press("8");
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(record().split, RecordSplit::Duration { minutes: 8 });
    opened.click_on(AccessibleRole::RadioButton, "Par taille");
    opened.work_done();
    assert_eq!(record().split, RecordSplit::Size { megabytes: 4_000 });
    let field = opened.item(AccessibleRole::Spinbox, "Taille de chaque fichier");
    let value = field.accessible_string_property(AccessibleStringProperty::Value);
    assert_eq!(value, Some("4000".into()));
    opened.click_on(AccessibleRole::RadioButton, "Jamais");
    opened.work_done();
    assert_eq!(record().split, RecordSplit::Never);
    assert!(opened.items(AccessibleRole::Spinbox).is_empty());
}

#[test]
fn escape_gives_the_amount_back_and_keeps_the_one_that_was_saved() {
    let app = TestApp::with_engine("recording-escape");
    let opened = Opened::on_settings(&app, Section::Recording);
    opened.click_on(AccessibleRole::RadioButton, "Par durée");
    opened.work_done();
    opened.click_on(AccessibleRole::Spinbox, "Durée de chaque fichier");
    opened.hold(&[Key::Control], "a");
    opened.press("9");
    let typed = || {
        let field = opened.item(AccessibleRole::Spinbox, "Durée de chaque fichier");
        field.accessible_string_property(AccessibleStringProperty::Value)
    };
    assert_eq!(typed(), Some("9".into()));
    opened.press(Key::Escape);
    assert_eq!(typed(), Some("30".into()));
    opened.press(Key::Tab);
    opened.work_done();
    let split = app.core.config().record.split;
    assert_eq!(split, RecordSplit::Duration { minutes: 30 });
}

#[test]
fn the_replay_saved_apart_is_told_when_the_quality_differs() {
    let app = TestApp::new("recording-apart");
    let set = |include, fps| {
        app.core
            .update(|settings| {
                let engine = &mut settings.engine;
                engine.record.include_replay = include;
                let mut video = RecordVideo::from_video(&engine.video);
                video.fps = fps;
                engine.record.video = Some(video);
            })
            .expect("update");
    };
    let fps = app.core.config().video.fps;
    let opened = Opened::on_settings(&app, Section::Recording);
    for (include, fps, told) in [(true, fps, false), (true, 24, true), (false, 24, false)] {
        set(include, fps);
        opened.page.settings().refresh();
        let help = RecordingSettings::get(opened.page.ui()).get_replay_help();
        assert_eq!(!help.is_empty(), told, "{include} {fps}");
    }
}

#[test]
fn arrows_choose_the_split_and_every_control_can_be_read() {
    let app = TestApp::with_engine("recording-keys");
    let opened = Opened::on_settings(&app, Section::Recording);
    opened.click_on(AccessibleRole::RadioButton, "Jamais");
    opened.press(Key::LeftArrow);
    opened.work_done();
    opened.assert_focus(AccessibleRole::RadioButton, "Par taille");
    opened.press(Key::RightArrow);
    opened.press(Key::RightArrow);
    opened.work_done();
    opened.assert_focus(AccessibleRole::RadioButton, "Par durée");
    let split = app.core.config().record.split;
    assert_eq!(split, RecordSplit::Duration { minutes: 30 });
    opened.resize(900, 600);
    assert!(opened.reach_every_control() >= 17);
    opened.assert_every_language_fits(&app);
}

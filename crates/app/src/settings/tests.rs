use palaclips_app_core::testing::TestApp;
use palaclips_engine::events::EngineState;
use slint::Model;
use slint::private_unstable_api::re_exports::{AccessibleRole, AccessibleStringProperty, ItemRc};

use super::*;
use crate::testing::{LostStates, Opened, is_enabled, label, state_changed};
use crate::ui::{Place, Shell};

mod defaults;
mod games;
mod general;
mod hardware;
mod hotkeys;
mod playback;
mod quality;
mod recording;
mod storage;
mod updates;

impl Opened {
    fn on_settings(app: &TestApp, section: Section) -> Self {
        let opened = Self::at(app, Place::Settings);
        opened.choose_section(section);
        opened.work_done();
        opened
    }

    fn choose_section(&self, section: Section) {
        Settings::get(self.page.ui()).invoke_open_section(part_of(section));
        self.settle();
    }

    // A click only reaches what is in view.
    fn show_the_whole_section(&self) {
        self.resize(1180, 1200);
    }

    // The frame rate restarts a running replay: it waits for "Apply".
    fn change_the_rate(&self, fps: u32) {
        let draft = self.page.settings().draft();
        draft.edit(|config| config.video.fps = fps);
        self.settle();
    }

    fn part_shown(&self) -> SettingsPart {
        Settings::get(self.page.ui()).get_part()
    }
}

fn is(item: &ItemRc, what: AccessibleStringProperty) -> bool {
    item.accessible_string_property(what) == Some("true".into())
}

#[test]
fn every_section_opens_from_the_list_under_its_name() {
    let app = TestApp::new("settings-sections");
    let opened = Opened::at(&app, Place::Settings);
    let names = [
        "Replay et qualité",
        "Matériel",
        "Jeux",
        "Raccourcis",
        "Stockage",
        "Lecture et galerie",
        "Général",
    ];
    for (section, name) in Section::ALL.into_iter().zip(names) {
        opened.click_on(AccessibleRole::ListItem, name);
        opened.work_done();
        assert_eq!(opened.part_shown(), part_of(section));
        assert_eq!(section_of(opened.part_shown()), section);
        let item = opened.item(AccessibleRole::ListItem, name);
        assert!(is(&item, AccessibleStringProperty::ItemSelected));
        let titles = opened.items(AccessibleRole::Text);
        assert!(titles.iter().any(|title| label(title) == name), "{name}");
    }
}

#[test]
fn no_control_of_a_section_is_taken_for_a_choice_of_another() {
    let app = TestApp::with_engine("settings-ids");
    let opened = Opened::on_settings(&app, Section::Replay);
    let mut states = LostStates::watched_from(opened.window());
    for section in Section::ALL.into_iter().chain([Section::General]) {
        opened.choose_section(section);
        opened.work_done();
        let taken = states.inherited(opened.window());
        assert_eq!(taken, Vec::<String>::new(), "{section:?}");
    }
    opened.show_the_whole_section();
    opened.click_on(AccessibleRole::Button, "Réinitialiser…");
    assert_eq!(states.inherited(opened.window()), Vec::<String>::new());
}

#[test]
fn a_page_says_in_its_title_that_all_of_it_restarts_the_replay() {
    let app = TestApp::new("settings-restarts");
    let opened = Opened::at(&app, Place::Capture);
    let shell = Shell::get(opened.page.ui());
    let says = |told: &str| {
        let texts = opened.items(AccessibleRole::Text);
        texts.iter().any(|text| label(text) == told)
    };
    let (all, most) = (
        "Tout changement redémarre le replay armé",
        "Tout changement, sauf un nom, redémarre le replay armé",
    );
    assert!(says(all));
    shell.invoke_open_view(Place::Audio);
    opened.settle();
    assert!(says(most) && !says(all));
    shell.invoke_open_view(Place::Settings);
    for section in Section::ALL {
        opened.choose_section(section);
        opened.work_done();
        assert_eq!(says(all), section == Section::Games, "{section:?}");
        assert!(!says(most), "{section:?}");
    }
}

#[test]
fn the_settings_open_again_on_the_last_section() {
    let app = TestApp::new("settings-last");
    let opened = Opened::on_settings(&app, Section::Storage);
    let shell = Shell::get(opened.page.ui());
    shell.invoke_open_view(Place::Audio);
    shell.invoke_open_view(Place::Settings);
    assert_eq!(opened.part_shown(), SettingsPart::Storage);
}

#[test]
fn a_change_that_waits_is_settled_before_another_section_opens() {
    let app = TestApp::with_engine("settings-leave");
    let opened = Opened::on_settings(&app, Section::Replay);
    opened.believe_armed();
    let shell = Shell::get(opened.page.ui());
    let saved = || app.core.config().video.fps;
    let before = saved();

    opened.change_the_rate(30);
    opened.choose_section(Section::Games);
    assert!(shell.get_leave().open);
    assert!(shell.get_leave().pages.contains("Replay et qualité"));
    assert_eq!(opened.part_shown(), SettingsPart::Replay);
    shell.invoke_discard();
    opened.work_done();
    assert_eq!(opened.part_shown(), SettingsPart::Games);
    assert_eq!(saved(), before);

    opened.choose_section(Section::Replay);
    opened.change_the_rate(120);
    opened.choose_section(Section::Storage);
    shell.invoke_apply();
    opened.work_done();
    assert_eq!(opened.part_shown(), SettingsPart::Storage);
    assert_eq!(saved(), 120);
    assert!(!shell.get_leave().open);
}

#[test]
fn what_a_section_said_does_not_follow_to_the_next_one() {
    let app = TestApp::with_engine("settings-notice");
    let opened = Opened::on_settings(&app, Section::Replay);
    opened.believe_armed();
    opened.change_the_rate(30);
    opened.receive(state_changed(EngineState::Idle));
    opened.work_done();
    assert_eq!(opened.footer().get_notice(), "Réglages appliqués");
    opened.choose_section(Section::Games);
    assert_eq!(opened.footer().get_notice(), "");
}

#[test]
fn the_focus_goes_back_to_the_section_once_the_change_is_settled() {
    let app = TestApp::with_engine("settings-focus");
    let opened = Opened::on_settings(&app, Section::Replay);
    opened.believe_armed();
    for button in ["Ne pas appliquer", "Appliquer"] {
        opened.change_the_rate(30);
        opened.click_on(AccessibleRole::Button, button);
        opened.work_done();
        assert_eq!(opened.footer().get_warning(), "");
        opened.assert_focus(AccessibleRole::ListItem, "Replay et qualité");
    }
}

#[test]
fn a_section_that_was_left_tells_its_refusal_where_the_user_is() {
    let app = TestApp::with_engine("settings-refused");
    let opened = Opened::on_settings(&app, Section::Replay);
    let draft = opened.page.settings().draft();
    draft.edit(|config| config.replay.duration_secs = 1);
    opened.choose_section(Section::Storage);
    opened.work_done();
    assert_ne!(opened.footer().get_error(), "");
    assert_ne!(app.core.config().replay.duration_secs, 1);
    opened.choose_section(Section::Games);
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn the_sections_are_told_as_a_list_with_the_chosen_one() {
    let app = TestApp::new("settings-list");
    let opened = Opened::on_settings(&app, Section::Games);
    let sections = Settings::get(opened.page.ui()).get_sections();
    let keys: Vec<_> = sections.iter().map(|row| row.name).collect();
    assert_eq!(keys, Section::ALL.map(Section::name_key));
    let items = opened.items(AccessibleRole::ListItem).into_iter();
    let chosen = items.filter(|item| is(item, AccessibleStringProperty::ItemSelected));
    let names: Vec<_> = chosen.map(|item| label(&item)).collect();
    assert_eq!(names, ["Réglages", "Jeux"]);
}

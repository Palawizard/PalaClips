use palaclips_app_core::settings::{DiscordPlan, Opening};

use super::general::{checked, chosen};
use super::*;
use crate::ui::PlaybackSettings;

#[test]
fn one_click_plays_a_clip_as_soon_as_it_is_chosen() {
    let app = TestApp::new("playback-one-click");
    let opened = Opened::on_settings(&app, Section::Playback);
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
fn what_a_clip_opens_with_is_saved_as_soon_as_it_is_chosen() {
    let app = TestApp::new("playback-opening");
    let opened = Opened::on_settings(&app, Section::Playback);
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
fn the_discord_plan_is_saved_as_soon_as_it_is_chosen() {
    let app = TestApp::new("playback-discord");
    let opened = Opened::on_settings(&app, Section::Playback);
    let group = "Abonnement Discord";
    assert_eq!(chosen(&opened, group), "Sans Nitro");
    let shown = PlaybackSettings::get(opened.page.ui());
    for (place, name, plan) in [
        (1, "Nitro Basic", DiscordPlan::NitroBasic),
        (2, "Nitro", DiscordPlan::Nitro),
        (0, "Sans Nitro", DiscordPlan::Free),
    ] {
        shown.invoke_choose_discord_plan(place);
        opened.work_done();
        assert_eq!(app.core.discord_plan(), plan);
        assert_eq!(chosen(&opened, group), name);
    }
}

#[test]
fn asking_before_a_clip_is_replaced_can_be_turned_off_and_on() {
    let app = TestApp::new("playback-ask");
    let opened = Opened::on_settings(&app, Section::Playback);
    let name = "Demander avant de remplacer un clip";
    for asks in [false, true] {
        opened.click_on(AccessibleRole::Switch, name);
        opened.work_done();
        assert_eq!(app.core.player().ask_before_replacing, asks);
        assert_eq!(checked(&opened, name), asks);
    }
}

use palaclips_app_core::system::PickedApp;

use super::*;
use crate::testing::is_whole;

const CHOOSE: &str = "Choisir une appli pour la piste Jeu";
const AUTOMATIC: &str = "Suivi automatique";

fn fixed(app: &TestApp) -> Option<String> {
    app.core.config().audio.game_exe
}

impl Opened {
    fn choose_for_the_game(&self) {
        self.click_on(AccessibleRole::Button, CHOOSE);
        self.settle();
        let search = self.item(AccessibleRole::TextInput, "Rechercher");
        assert!(has_focus(self.window(), &search));
    }

    fn offers_the_automatic_choice(&self) -> bool {
        let buttons = self.items(AccessibleRole::Button);
        let label =
            |item: &ItemRc| item.accessible_string_property(AccessibleStringProperty::Label);
        buttons
            .iter()
            .any(|item| label(item).is_some_and(|said| said == AUTOMATIC))
    }
}

#[test]
fn the_game_track_keeps_the_chosen_application_until_it_follows_the_game_again() {
    let app = with_engine("audio-game", &["Discord"]);
    let opened = Opened::on_audio(&app, &[session("Zoom", 0.4), session("Steam", 0.0)]);
    assert_eq!(opened.detail("Jeu"), "Suit le jeu au premier plan");
    assert!(!opened.offers_the_automatic_choice());
    opened.choose_for_the_game();
    opened.click_on(AccessibleRole::Button, "Choisir Zoom");
    opened.work_done();
    assert_eq!(fixed(&app).as_deref(), Some("Zoom.exe"));
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    opened.assert_on_the_tracks();
    opened.hear(&[session("Zoom", 0.4), session("Steam", 0.0)]);
    assert_eq!(opened.detail("Jeu"), "Toujours : Zoom.exe");
    assert_eq!(opened.others(), ["Steam"]);
    opened.reach_every_control();
    opened.item(AccessibleRole::Button, "Ajouter Steam");
    opened.hear(&[session("Steam", 0.0)]);
    assert_eq!(opened.detail("Jeu"), "Toujours : Zoom.exe · pas lancée");
    opened.click_on(AccessibleRole::Button, AUTOMATIC);
    opened.work_done();
    assert_eq!(fixed(&app), None);
    assert_eq!(opened.detail("Jeu"), "Suit le jeu au premier plan");
    opened.assert_on_the_tracks();
}

#[test]
fn an_application_that_is_not_running_is_chosen_from_its_file_for_the_game_track() {
    let app = with_engine("audio-game-file", &["Discord"]);
    let opened = Opened::on_audio(&app, &[session("Zoom", 0.4)]);
    opened.choose_for_the_game();
    browse(&opened, Some("C:/Apps/discord.exe"));
    let said = opened.audio_shown().get_browse_error();
    assert!(said.ends_with("a déjà sa piste."), "{said}");
    browse(&opened, Some("C:/Jeux/Game.exe"));
    opened.work_done();
    assert_eq!(fixed(&app).as_deref(), Some("Game.exe"));
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    assert_eq!(opened.audio_shown().get_browse_error(), "");
    assert_eq!(opened.detail("Jeu"), "Toujours : Game.exe · pas lancée");
}

#[test]
fn a_choice_that_is_left_changes_nothing_and_the_list_adds_tracks_again() {
    let app = with_engine("audio-game-left", &[]);
    let opened = Opened::on_audio(&app, &[session("Zoom", 0.4)]);
    opened.choose_for_the_game();
    opened.click_on(AccessibleRole::Button, "Annuler");
    opened.settle();
    opened.assert_on_the_tracks();
    opened.choose_for_the_game();
    let shell = Shell::get(opened.page.ui());
    shell.invoke_open_view(Place::Status);
    shell.invoke_open_view(Place::Audio);
    opened.hear(&[session("Zoom", 0.4)]);
    opened.click_on(AccessibleRole::Button, "Ajouter Zoom");
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!((audio.game_exe, audio.app_tracks.len()), (None, 1));
}

#[test]
fn the_game_the_engine_still_follows_is_not_taken_for_the_new_choice() {
    let app = with_engine("audio-game-armed", &[]);
    let opened = Opened::on_audio(&app, &[session("Zoom", 0.4)]);
    opened.believe_armed();
    let audio = opened.page.audio();
    audio.follow_for_the_game(Some("Zoom.exe"));
    opened.work_done();
    assert_eq!(opened.detail("Jeu"), "Toujours : Zoom.exe");
    assert_eq!(fixed(&app), None, "it waits for « Appliquer »");
    assert_ne!(opened.footer().get_warning(), "");
    audio.choose_game_app();
    opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
    opened.work_done();
    assert_eq!(opened.detail("Jeu"), "Suit le jeu au premier plan");
    assert!(!opened.audio_shown().get_choosing_game());
    audio.picked(
        &opened.page,
        Ok(PickedApp {
            exe_name: "Zoom.exe".into(),
            app_name: "Zoom".into(),
        }),
    );
    assert_eq!(opened.names().len(), 4, "a track again, not the game");
}

#[test]
fn the_list_comes_into_view_with_the_choice_and_every_control_is_reached() {
    let app = recording("audio-game-view", &["Discord"]);
    let opened = Opened::on_audio(&app, &[session("Zoom", 0.4), session("Steam", 0.0)]);
    opened.resize(900, 600);
    opened.choose_for_the_game();
    let first = opened.item(AccessibleRole::Button, "Choisir Zoom");
    assert!(is_whole(opened.window(), &first), "the list is out of view");
    let calibrate = opened.item(AccessibleRole::Button, "Calibrer");
    for _ in 0..30 {
        if !has_focus(opened.window(), &calibrate) {
            opened.hold(&[Key::Shift], Key::Backtab);
        }
    }
    assert!(has_focus(opened.window(), &calibrate));
    opened.press(Key::Home);
    opened.reach_every_control();
}

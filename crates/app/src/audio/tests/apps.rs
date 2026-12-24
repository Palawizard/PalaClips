use palaclips_app_core::system::PickedApp;
use slint::SharedPixelBuffer;

use super::*;
use crate::desktop;

#[test]
fn an_application_is_added_then_removed_and_the_focus_goes_to_the_tracks() {
    let app = with_engine("audio-add", &[]);
    let opened = Opened::on_audio(&app, &[session("Discord", 0.4)]);
    opened.click_on(AccessibleRole::Button, "Ajouter Discord");
    opened.work_done();
    assert_eq!(
        app.core.config().audio.app_tracks[0].exe_name,
        "Discord.exe"
    );
    opened.assert_on_the_tracks();
    opened.hear(&[session("Discord", 0.4)]);
    assert!(opened.others().is_empty());
    opened.click_on(AccessibleRole::Button, "Retirer Discord");
    opened.work_done();
    assert!(app.core.config().audio.app_tracks.is_empty());
    opened.assert_on_the_tracks();
}

#[test]
fn the_other_applications_are_searched_and_do_not_move_under_the_focus() {
    let app = recording("audio-others", &[]);
    let quiet = [session("Discord", 0.0), session("Zoom", 0.0)];
    let opened = Opened::on_audio(&app, &quiet);
    assert_eq!(opened.others(), ["Discord", "Zoom"]);
    let add = opened.item(AccessibleRole::Button, "Ajouter Discord");
    assert!(ask_focus(opened.window(), &add));
    opened.settle();
    opened.hear(&[session("Discord", 0.0), session("Zoom", 0.5)]);
    assert_eq!(opened.others(), ["Discord", "Zoom"]);
    let search = opened.item(AccessibleRole::TextInput, "Rechercher");
    assert!(ask_focus(opened.window(), &search));
    opened.settle();
    opened.hear(&[session("Discord", 0.0), session("Zoom", 0.5)]);
    assert_eq!(opened.others(), ["Zoom", "Discord"]);
    let levels: Vec<f32> = opened.audio_shown().get_candidate_levels().iter().collect();
    assert!(levels[0] > 0.5 && levels[1] == 0.0, "{levels:?}");
    write(&search, "disc");
    opened.settle();
    assert_eq!(opened.others(), ["Discord"]);
    write(&search, "rien");
    opened.settle();
    assert!(opened.others().is_empty());
    assert_ne!(opened.audio_shown().get_no_candidate(), "");
    opened.press(Key::Escape);
    assert_eq!((value(&search).as_str(), opened.others().len()), ("", 2));
    assert!(has_focus(opened.window(), &search));
}

#[test]
fn an_application_with_a_window_but_no_sound_is_offered_too() {
    let app = with_engine("audio-window-only", &["Steam"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.4)]);
    assert!(opened.detail("Steam").ends_with("pas lancée"));
    let audio = opened.page.audio();
    audio.windows_listed(Ok(vec![window_of("Steam", 8), window_of("Notepad", 9)]));
    opened.settle();
    assert!(!opened.detail("Steam").ends_with("pas lancée"));
    assert_eq!(opened.others(), ["Firefox", "Notepad"]);
    opened.click_on(AccessibleRole::Button, "Ajouter Notepad");
    opened.work_done();
    assert_eq!(
        app.core.config().audio.app_tracks[1].exe_name,
        "Notepad.exe"
    );
}

#[test]
fn an_application_picked_from_its_file_gets_its_track() {
    let app = with_engine("audio-browse", &["Discord"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.0)]);
    browse(&opened, None);
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    browse(&opened, Some("C:/Apps/Mumble.exe"));
    opened.work_done();
    let tracks = app.core.config().audio.app_tracks;
    assert_eq!(tracks[1].exe_name, "Mumble.exe");
    opened.assert_on_the_tracks();
    assert_eq!(opened.audio_shown().get_browse_error(), "");
}

#[test]
fn a_file_picker_that_does_not_open_says_so_and_can_be_asked_again() {
    let app = with_engine("audio-browse-refused", &[]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.0)]);
    dialogs::REFUSED.set(Some(Localized::new("internal_error")));
    browse(&opened, Some("C:/Apps/Mumble.exe"));
    assert!(app.core.config().audio.app_tracks.is_empty());
    assert_eq!(
        opened.audio_shown().get_browse_error(),
        "Erreur interne de PalaClips : relance l'application."
    );
    browse(&opened, Some("C:/Apps/Mumble.exe"));
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    assert_eq!(opened.audio_shown().get_browse_error(), "");
}

#[test]
fn a_file_that_is_refused_is_told_where_the_user_went() {
    let app = recording("audio-browse-away", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    let (shown, shell) = (opened.audio_shown(), Shell::get(opened.page.ui()));
    let notice = || Status::get(opened.page.ui()).get_notice();
    let unreadable = || Err(Localized::new("internal_error"));
    let why = "Erreur interne de PalaClips : relance l'application.";
    opened.page.audio().picked(&opened.page, unreadable());
    assert_eq!(
        (notice(), shown.get_browse_error()),
        ("".into(), why.into())
    );
    shell.invoke_open_view(Place::Status);
    opened.page.audio().picked(&opened.page, unreadable());
    assert_eq!(notice(), why);
    opened.page.audio().picked(
        &opened.page,
        Ok(PickedApp {
            exe_name: "discord.exe".into(),
            app_name: "Discord".into(),
        }),
    );
    assert_eq!(notice(), "« Discord » a déjà sa piste.");
    shell.invoke_open_view(Place::Audio);
    opened.settle();
    assert_eq!(shown.get_browse_error(), "", "it was told already");
}

#[test]
fn an_application_that_has_its_track_is_not_added_twice() {
    let app = recording("audio-browse-twice", &["Discord"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.0)]);
    browse(&opened, Some("C:/Apps/discord.exe"));
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    let said = opened.audio_shown().get_browse_error();
    assert!(said.ends_with("a déjà sa piste."), "{said}");
    opened.reach_every_control();
    browse(&opened, None);
    assert_eq!(opened.audio_shown().get_browse_error(), "");
}

#[test]
fn a_track_and_an_application_to_add_show_their_icon() {
    let app = recording("audio-icons", &["Steam"]);
    let opened = Opened::on_audio(&app, &[]);
    let audio = opened.page.audio();
    let windows = vec![window_of("Steam", 41_011), window_of("Notepad", 41_012)];
    audio.windows_listed(Ok(windows));
    opened.work_done();
    let mut asked = desktop::icons_asked(41_011..=41_012);
    asked.sort_unstable();
    assert_eq!(asked, [41_011, 41_012]);
    let widths = || {
        let shown = opened.audio_shown();
        let tracks = shown.get_tracks();
        let steam = tracks.iter().find(|track| track.name == "Steam");
        let steam = steam.expect("track");
        let other = shown.get_candidates().iter().next().expect("application");
        [steam.picture, other.picture].map(|picture| picture.size().width)
    };
    assert_eq!(widths(), [0, 0]);
    for exe in ["steam.exe", "notepad.exe"] {
        let icon = SharedPixelBuffer::new(16, 16);
        opened.page.icon_read(exe.into(), Some(icon));
    }
    assert_eq!(widths(), [16, 16]);
}

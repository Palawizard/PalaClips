use super::*;

#[test]
fn a_name_is_saved_by_enter_and_escape_brings_the_old_one_back() {
    let app = with_engine("audio-name", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    opened.click_on(AccessibleRole::TextInput, "Nom de la piste Discord");
    opened.type_over("Amis");
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks[0].label, "Amis");
    opened.type_over("Copains");
    opened.press(Key::Escape);
    let field = opened.item(AccessibleRole::TextInput, "Nom de la piste Amis");
    assert_eq!(value(&field), "Amis");
    assert!(has_focus(opened.window(), &field));
}

#[test]
fn a_name_already_taken_is_refused_under_its_track() {
    let app = with_engine("audio-taken", &["Discord", "Spotify"]);
    let opened = Opened::on_audio(&app, &[]);
    opened.click_on(AccessibleRole::TextInput, "Nom de la piste Spotify");
    opened.type_over("discord");
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks[1].label, "Spotify");
    let key = opened
        .audio_shown()
        .get_tracks()
        .row_data(3)
        .expect("row")
        .key;
    assert_ne!(opened.track(&key).name_error, "");
    let field = opened.item(AccessibleRole::TextInput, "Nom de la piste Spotify");
    assert_eq!(value(&field), "Spotify");
    let refused = "« discord » est déjà le nom d'une autre piste.";
    opened.press(Key::Tab);
    assert_eq!(opened.track(&key).name_error, refused);
    write(&field, "discord");
    opened.settle();
    assert_eq!(opened.track(&key).name_error, refused);
    write(&field, "Spotify");
    opened.settle();
    assert_eq!(opened.track(&key).name_error, "");
    opened.click_on(AccessibleRole::TextInput, "Nom de la piste Spotify");
    opened.type_over("Musique");
    assert_eq!(opened.track(&key).name_error, "");
    assert_eq!(value(&field), "Musique");
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks[1].label, "Musique");
}

#[test]
fn a_name_refused_as_the_page_is_left_is_told_once_elsewhere() {
    let app = recording("audio-taken-left", &["Discord", "Spotify"]);
    let opened = Opened::on_audio(&app, &[]);
    let ui = opened.page.ui();
    let refused = "« discord » est déjà le nom d'une autre piste.";
    let type_it = || {
        opened.click_on(AccessibleRole::TextInput, "Nom de la piste Spotify");
        opened.type_over("discord");
    };
    let open = |place| {
        Shell::get(ui).invoke_open_view(place);
        opened.settle();
    };
    type_it();
    open(Place::Capture);
    assert_eq!(opened.footer().get_error(), refused);
    open(Place::Status);
    assert_eq!(Status::get(ui).get_notice(), "", "it was told already");
    open(Place::Audio);
    type_it();
    let link = opened.item(AccessibleRole::ListItem, "Capture");
    opened.click(inside(&link, 0.5, 0.5), PointerEventButton::Left);
    assert_eq!(Shell::get(ui).get_view(), Place::Capture);
    assert_eq!(opened.footer().get_error(), refused);
    open(Place::Audio);
    type_it();
    assert!(opened.page.may_close());
    opened.page.audio().close();
    let alerts = app.core.status().expect("status").alerts;
    let codes: Vec<_> = alerts.iter().map(|alert| alert.text.code).collect();
    assert_eq!(codes, ["track_name_taken"]);
}

#[test]
fn a_name_is_refused_as_long_as_another_track_has_it() {
    let app = recording("audio-taken-then-free", &["Discord", "Spotify"]);
    let opened = Opened::on_audio(&app, &[]);
    let shown = opened.audio_shown();
    let key = |name: &str| {
        let track = shown.get_tracks().iter().find(|track| track.name == name);
        track.expect("track").key
    };
    let (discord, spotify) = (key("Discord"), key("Spotify"));
    let refused = || opened.track(&spotify).name_error;
    shown.invoke_rename(spotify.clone(), "discord".into());
    shown.invoke_set_recorded(key("Micro"), false);
    opened.work_done();
    assert_ne!(refused(), "");
    shown.invoke_rename(discord, "Amis".into());
    opened.work_done();
    assert_eq!(refused(), "");
}

#[test]
fn a_refusal_goes_away_with_the_list_it_answered() {
    let app = recording("audio-refusals", &["Discord", "Spotify"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.0)]);
    opened.resize(1180, 1600);
    let shown = opened.audio_shown();
    let refused = || shown.get_browse_error();
    type End = (&'static str, fn(&Opened));
    let ends: [End; 4] = [
        ("add", |opened| {
            opened.audio_shown().invoke_add("Firefox.exe".into())
        }),
        ("remove", |opened| {
            let shown = opened.audio_shown();
            let tracks = shown.get_tracks();
            let discord = tracks.iter().find(|row| row.name == "Discord");
            shown.invoke_remove(discord.expect("Discord").key);
        }),
        ("discard", |opened| opened.footer().invoke_discard()),
        ("apply", |opened| opened.footer().invoke_apply()),
    ];
    for (name, end) in ends {
        browse(&opened, Some("C:/Apps/spotify.exe"));
        opened.hear(&[session("Firefox", 0.0)]);
        assert_eq!(refused(), "« spotify » a déjà sa piste.");
        end(&opened);
        opened.work_done();
        assert_eq!(refused(), "", "{name}");
    }
}

#[test]
fn a_press_on_a_button_saves_what_was_being_typed() {
    let app = with_engine("audio-press", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    opened.click_on(AccessibleRole::TextInput, "Nom de la piste Discord");
    opened.type_over("Amis");
    let switch = opened.item(AccessibleRole::Switch, "Enregistrer Jeu");
    let position = inside(&switch, 0.5, 0.5);
    let position = slint::LogicalPosition::new(position.0, position.1);
    let button = PointerEventButton::Left;
    for event in [
        slint::platform::WindowEvent::PointerMoved { position },
        slint::platform::WindowEvent::PointerPressed { position, button },
    ] {
        opened.screen.send(event);
    }
    opened.settle();
    let release = slint::platform::WindowEvent::PointerReleased { position, button };
    opened.screen.send(release);
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!(audio.app_tracks[0].label, "Amis");
    assert!(!audio.auto_game_track);
}

fn leave_while_typing(app: &TestApp, leave: fn(&Opened) -> bool) {
    let opened = Opened::on_audio(app, &[]);
    let shell = Shell::get(opened.page.ui());
    let track = || app.core.config().audio.app_tracks[0].clone();
    opened.click_on(AccessibleRole::TextInput, "Nom de la piste Discord");
    opened.type_over("Amis");
    assert!(leave(&opened));
    assert!(!shell.get_leave().open);
    opened.work_done();
    assert_eq!(track().label, "Amis");

    shell.invoke_open_view(Place::Audio);
    opened.settle();
    opened.believe_armed();
    opened.unfold_the_track("Amis");
    opened.click_on(AccessibleRole::Spinbox, "Décalage de Amis");
    opened.type_over("50");
    assert!(!leave(&opened));
    assert!(shell.get_leave().open);
    shell.invoke_apply();
    opened.work_done();
    assert_eq!(track().sync_offset_ms, 50);
}

#[test]
fn a_window_closed_during_typing_loses_nothing() {
    let app = with_engine("audio-typed-close", &["Discord"]);
    leave_while_typing(&app, |opened| opened.page.may_close());
}

#[test]
fn a_page_left_by_a_screen_reader_during_typing_loses_nothing() {
    let app = with_engine("audio-typed-leave", &["Discord"]);
    leave_while_typing(&app, |opened| {
        let shell = Shell::get(opened.page.ui());
        shell.invoke_open_view(Place::Status);
        shell.get_view() == Place::Status
    });
}

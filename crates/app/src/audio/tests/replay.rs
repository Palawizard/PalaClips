use super::*;

#[test]
fn a_change_waits_for_apply_while_the_replay_runs() {
    let app = with_engine("audio-armed", &["Discord"]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    opened.believe_armed();
    let shown = opened.audio_shown();
    let meters: Vec<i32> = shown.get_tracks().iter().map(|track| track.meter).collect();
    assert_eq!(meters, [0, 1, 2, 3]);
    shown.invoke_add("Spotify.exe".into());
    opened.work_done();
    let added = shown.get_tracks().row_data(3).expect("row");
    assert!(added.waits && added.meter == -1);
    assert_ne!(opened.footer().get_warning(), "");
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
    opened.work_done();
    assert_eq!(opened.names().len(), 4);
    opened.assert_on_the_tracks();
    opened.click_on(AccessibleRole::Button, "Ajouter Spotify");
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    let tracks = app.core.config().audio.app_tracks;
    assert_eq!(tracks[1].exe_name, "Spotify.exe");
    assert_eq!(
        [opened.footer().get_warning(), opened.footer().get_error()],
        ["", ""]
    );
    opened.assert_on_the_tracks();
}

#[test]
fn what_is_applied_during_a_recording_has_no_level_before_its_end() {
    let app = with_engine("audio-recording", &["Discord"]);
    app.receive(capture_of(app.core.config(), &[]));
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    opened.receive(state_changed(EngineState::Recording));
    let shown = opened.audio_shown();
    let meters = || -> Vec<(String, i32, bool)> {
        let tracks = shown.get_tracks();
        let shown = tracks.iter();
        shown
            .map(|track| (track.name.into(), track.meter, track.waits))
            .collect()
    };
    let track = |name: &str, meter, waits| (name.to_owned(), meter, waits);
    let before = [
        track("Mix complet", 0, false),
        track("Micro", 1, false),
        track("Discord", 2, false),
    ];
    shown.invoke_add("Spotify.exe".into());
    let expected = |spotify| [&before[..], &[spotify, track("Jeu", 3, false)]].concat();
    assert_eq!(meters(), expected(track("Spotify", -1, true)));
    opened.footer().invoke_apply();
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks.len(), 2);
    assert_eq!(meters(), expected(track("Spotify", -1, false)));
    let restarted = capture_of(app.core.config(), &[]);
    app.receive(restarted.clone());
    opened.receive(restarted);
    let after = [track("Spotify", 3, false), track("Jeu", 4, false)];
    assert_eq!(meters(), [&before[..], &after].concat());
}

#[test]
fn leaving_with_a_waiting_track_saves_it_or_drops_it() {
    let app = with_engine("audio-leave", &[]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4), session("Zoom", 0.0)]);
    opened.believe_armed();
    let (shown, shell) = (opened.audio_shown(), Shell::get(opened.page.ui()));
    let saved = || {
        let tracks = app.core.config().audio.app_tracks.into_iter();
        tracks.map(|track| track.exe_name).collect::<Vec<_>>()
    };
    shown.invoke_add("Spotify.exe".into());
    shell.invoke_open_view(Place::Capture);
    assert!(shell.get_leave().open);
    shell.invoke_discard();
    opened.work_done();
    assert_eq!(shell.get_view(), Place::Capture);
    assert_eq!(saved(), Vec::<String>::new());
    shell.invoke_open_view(Place::Audio);
    opened.work_done();
    opened.hear(&[session("Spotify", 0.4), session("Zoom", 0.0)]);
    shown.invoke_add("Zoom.exe".into());
    shell.invoke_open_view(Place::Capture);
    shell.invoke_apply();
    opened.work_done();
    assert_eq!(shell.get_view(), Place::Capture);
    assert_eq!(saved(), ["Zoom.exe"]);
}

#[test]
fn a_stop_during_a_save_does_not_forget_what_waited() {
    let app = with_engine("audio-stop-during-save", &["Discord"]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    opened.believe_armed();
    let shown = opened.audio_shown();
    let tracks = shown.get_tracks();
    let discord = tracks.iter().find(|track| track.name == "Discord");
    let key = discord.expect("track").key;
    shown.invoke_rename(key, "Amis".into());
    shown.invoke_add("Spotify.exe".into());
    opened.receive(state_changed(EngineState::Idle));
    opened.work_done();
    opened.work_done();
    let tracks = app.core.config().audio.app_tracks;
    let names: Vec<&str> = tracks.iter().map(|track| track.label.as_str()).collect();
    assert_eq!(names, ["Amis", "Spotify"]);
    assert_eq!(opened.footer().get_warning(), "");
}

#[test]
fn a_refused_change_is_told_on_the_page_that_took_its_place() {
    let app = recording("audio-refused-away", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    let shell = Shell::get(opened.page.ui());
    let notice = || Status::get(opened.page.ui()).get_notice();
    opened.audio_shown().invoke_set_gain(6);
    opened.work_done();
    let why = "Le moteur PalaClips est arrêté.";
    assert_eq!(opened.footer().get_error(), why);
    opened.audio_shown().invoke_set_gain(3);
    shell.invoke_open_view(Place::Status);
    assert_eq!(notice(), "");
    opened.work_done();
    assert_eq!(notice(), why);
    shell.invoke_open_view(Place::Audio);
    opened.settle();
    assert_eq!(opened.footer().get_error(), "", "it was told already");
    opened.audio_shown().invoke_set_gain(3);
    shell.invoke_open_view(Place::Capture);
    opened.work_done();
    assert_eq!(opened.footer().get_error(), why);
}

#[test]
fn a_save_does_not_hide_why_the_other_page_was_refused() {
    let app = with_engine("audio-refused-elsewhere", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let shown = opened.audio_shown();
    let refused = || Localized::new("settings_read_only");
    for (from, stays) in [(Owner::Capture, true), (Owner::Audio, false)] {
        shown.invoke_set_gain(if stays { 3 } else { 6 });
        opened.page.fail_from(from, refused());
        assert_ne!(opened.footer().get_error(), "");
        opened.work_done();
        assert_eq!(opened.footer().get_error() != "", stays, "{from:?}");
    }
    assert_eq!(app.core.config().audio.microphone_gain_db, 6.0);
}

#[test]
fn a_change_made_while_the_replay_starts_again_still_waits_for_apply() {
    let app = with_engine("audio-restart", &[]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4), session("Zoom", 0.0)]);
    opened.believe_armed();
    let shown = opened.audio_shown();
    shown.invoke_add("Spotify.exe".into());
    opened.footer().invoke_apply();
    shown.invoke_add("Zoom.exe".into());
    opened.work_done();
    for event in [
        capture_started(&[]),
        state_changed(EngineState::ReplayArmed),
    ] {
        app.receive(event.clone());
        opened.receive(event);
    }
    opened.work_done();
    let saved = app.core.config().audio.app_tracks;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].exe_name, "Spotify.exe");
    assert_ne!(opened.footer().get_warning(), "");
    assert_eq!(opened.names().len(), 5);
}

#[test]
fn what_the_end_of_the_replay_saves_does_not_hide_an_earlier_refusal() {
    let app = with_engine("audio-refused-then-stopped", &[]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    opened.believe_armed();
    let shown = opened.audio_shown();
    shown.invoke_add("Spotify.exe".into());
    let refused = Localized::new("settings_read_only");
    opened
        .page
        .audio()
        .draft()
        .fail(Some(Owner::Audio), refused);
    let why = opened.footer().get_error();
    assert_ne!(why, "");
    opened.receive(state_changed(EngineState::Idle));
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    assert_eq!(opened.footer().get_error(), why);
    shown.invoke_set_gain(3);
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn a_failure_from_elsewhere_is_said_by_the_footer_and_kept_for_the_status_page() {
    let app = with_engine("audio-failure-elsewhere", &[]);
    let opened = Opened::on_audio(&app, &[]);
    crate::window::tell(vec![Localized::new("disk_full")]);
    opened.settle();
    assert_ne!(opened.footer().get_error(), "");
    let kept = app.core.status().expect("status").alerts;
    assert!(kept.iter().any(|alert| alert.text.code == "disk_full"));
}

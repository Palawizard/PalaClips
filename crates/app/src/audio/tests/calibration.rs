use super::*;

fn calibration() -> palaclips_engine::calibrate::Calibration {
    palaclips_engine::calibrate::Calibration {
        tracks: Vec::new(),
        mix_ms: None,
        microphone_ms: Some(-420),
        game_ms: Some(0),
        apps: vec![AppProposal {
            exe_name: "Discord.exe".into(),
            offset_ms: 12,
        }],
    }
}

#[test]
fn a_calibration_that_cannot_run_says_why_and_gives_the_focus_back() {
    let app = recording("audio-calibrate", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    let shown = Calibration::get(opened.page.ui());
    opened.click_on(AccessibleRole::Button, "Calibrer");
    assert_eq!(shown.get_phase(), CalibrationPhase::Confirm);
    opened.assert_focus(AccessibleRole::Button, "Démarrer");
    opened.reach_every_control();
    opened.click_on(AccessibleRole::Button, "Démarrer");
    assert_eq!(shown.get_phase(), CalibrationPhase::Running);
    opened.assert_focus(AccessibleRole::ListItem, "Calibrage en cours");
    let worker = &opened.page.audio().calibration.worker;
    assert!(worker.wait(Duration::from_secs(20)));
    main_thread::run();
    opened.settle();
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
    let said = shown.get_error();
    assert!(
        said.starts_with(char::is_uppercase) && said.ends_with('.'),
        "{said}"
    );
    opened.assert_focus(AccessibleRole::Button, "Calibrer");
    opened.click_on(AccessibleRole::Button, "Calibrer");
    assert_eq!(shown.get_error(), "", "it was about the last try");
    assert!(!is_enabled(
        &opened.item(AccessibleRole::Button, "Calibrer")
    ));
    opened.click_on(AccessibleRole::Button, "Annuler");
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
    opened.assert_focus(AccessibleRole::Button, "Calibrer");
}

#[test]
fn the_proposed_offsets_are_applied_at_once_even_while_the_replay_runs() {
    let app = with_engine("audio-proposals", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    opened.believe_armed();
    let shown = Calibration::get(opened.page.ui());
    shown.invoke_ask();
    opened.settle();
    opened.page.audio().calibrated(Ok(calibration()));
    opened.settle();
    assert_eq!(shown.get_phase(), CalibrationPhase::Done);
    let list = opened.item(AccessibleRole::List, "Résultat du calibrage");
    assert!(has_focus(opened.window(), &list));
    assert_ne!(shown.get_restart(), "");
    assert_eq!(read_without_a_role(opened.window()), Vec::<String>::new());
    assert!(opened.reach_every_control() >= 20);
    opened.resize(900, 600);
    opened.press(Key::Home);
    assert!(opened.reach_every_control() >= 20);
    opened.assert_every_language_fits(&app);
    opened.resize(1180, 1200);
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!(audio.microphone_sync_offset_ms, -420);
    assert_eq!(audio.app_tracks[0].sync_offset_ms, 12);
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
    opened.assert_focus(AccessibleRole::Button, "Recalibrer");
}

#[test]
fn proposals_that_are_refused_stay_there_to_be_applied_again() {
    let app = recording("audio-proposals-refused", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let shown = Calibration::get(opened.page.ui());
    opened.page.audio().calibrated(Ok(calibration()));
    opened.settle();
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    assert_eq!(
        opened.footer().get_error(),
        "Le moteur PalaClips est arrêté."
    );
    assert_eq!(shown.get_phase(), CalibrationPhase::Done);
    let apply = opened.item(AccessibleRole::Button, "Appliquer");
    assert!(is_enabled(&apply) && has_focus(opened.window(), &apply));
    opened.click_on(AccessibleRole::Button, "Ignorer");
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
}

#[test]
fn a_result_waits_from_window_to_window_until_it_is_applied_or_ignored() {
    let app = with_engine("audio-calibrated-alone", &[]);
    let mut opened = Opened::at(&app, Place::Status);
    let phase = |opened: &Opened| Calibration::get(opened.page.ui()).get_phase();
    for button in ["Appliquer", "Ignorer"] {
        app.calibrate(|| Ok(calibration())).expect("result");
        opened.reopen(&app, Place::Status);
        for _ in 0..2 {
            opened.reopen(&app, Place::Audio);
            assert_eq!(phase(&opened), CalibrationPhase::Done);
        }
        opened.click_on(AccessibleRole::Button, button);
        opened.work_done();
        assert_eq!(phase(&opened), CalibrationPhase::Idle);
        opened.reopen(&app, Place::Audio);
        assert_eq!(phase(&opened), CalibrationPhase::Idle, "{button}");
    }
    assert_eq!(app.core.config().audio.microphone_sync_offset_ms, -420);
}

#[test]
fn another_setting_that_is_saved_leaves_the_result_there() {
    let app = with_engine("audio-calibrated-then-changed", &[]);
    app.calibrate(|| Ok(calibration())).expect("result");
    let opened = Opened::on_audio(&app, &[]);
    opened.audio_shown().invoke_set_gain(3);
    opened.work_done();
    assert_eq!(app.core.config().audio.microphone_gain_db, 3.0);
    let shown = Calibration::get(opened.page.ui());
    assert_eq!(shown.get_phase(), CalibrationPhase::Done);
    assert!(app.core.last_calibration().is_some());
}

#[test]
fn a_result_applied_as_the_window_closes_does_not_come_back() {
    let app = with_engine("audio-applied-then-closed", &[]);
    app.calibrate(|| Ok(calibration())).expect("result");
    let mut opened = Opened::on_audio(&app, &[]);
    opened.click_on(AccessibleRole::Button, "Appliquer");
    assert!(opened.page.worker().wait(Duration::from_secs(20)));
    opened.reopen(&app, Place::Audio);
    let shown = Calibration::get(opened.page.ui());
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
    assert_eq!(app.core.config().audio.microphone_sync_offset_ms, -420);
}

#[test]
fn a_window_opened_during_a_calibration_shows_it_and_gets_its_result() {
    let app = recording("audio-calibrating-reopened", &[]);
    let opened = app.calibrate(|| {
        let opened = Opened::on_audio(&app, &[]);
        let phase = Calibration::get(opened.page.ui()).get_phase();
        assert_eq!(phase, CalibrationPhase::Running);
        let button = opened.item(AccessibleRole::Button, "Calibrer");
        assert!(!is_enabled(&button));
        opened.page.audio().calibrated(Ok(calibration()));
        opened.settle();
        let phase = Calibration::get(opened.page.ui()).get_phase();
        assert_eq!(phase, CalibrationPhase::Done);
        Ok(calibration())
    });
    assert!(opened.is_ok());
}

#[test]
fn the_proposals_are_not_applied_with_a_change_that_waits() {
    let app = with_engine("audio-proposals-blocked", &[]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    opened.believe_armed();
    let shown = Calibration::get(opened.page.ui());
    opened.page.audio().calibrated(Ok(calibration()));
    opened.settle();
    assert!(shown.get_can_apply());
    opened.audio_shown().invoke_add("Spotify.exe".into());
    opened.settle();
    assert!(!shown.get_can_apply());
    shown.invoke_apply();
    opened.work_done();
    let audio = app.core.config().audio;
    assert!(audio.app_tracks.is_empty() && audio.microphone_sync_offset_ms == 0);
    assert_eq!(shown.get_phase(), CalibrationPhase::Done);
}

#[test]
fn a_change_made_during_a_calibration_is_saved_at_once() {
    let app = with_engine("audio-calibrate-change", &[]);
    let opened = Opened::on_audio(&app, &[]);
    opened.believe_armed();
    let running = &opened.page.audio().calibration.assistant;
    assert!(running.borrow_mut().start());
    opened.receive(state_changed(EngineState::Idle));
    opened.click_on(AccessibleRole::Switch, "Enregistrer Jeu");
    opened.work_done();
    assert!(!app.core.config().audio.auto_game_track);
    let footer = opened.footer();
    assert_eq!([footer.get_warning(), footer.get_error()], ["", ""]);
}

#[test]
fn a_calibration_goes_on_while_another_page_is_shown() {
    let app = recording("audio-calibrate-away", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let shell = Shell::get(opened.page.ui());
    let shown = Calibration::get(opened.page.ui());
    assert!(
        opened
            .page
            .audio()
            .calibration
            .assistant
            .borrow_mut()
            .start()
    );
    shell.invoke_open_view(Place::Status);
    opened.settle();
    shell.invoke_open_view(Place::Audio);
    opened.settle();
    assert_eq!(shown.get_phase(), CalibrationPhase::Running);
    let progress = opened.item(AccessibleRole::ListItem, "Calibrage en cours");
    assert!(!has_focus(opened.window(), &progress));
    let button = opened.item(AccessibleRole::Button, "Calibrer");
    assert!(!is_enabled(&button));
}

#[test]
fn a_calibration_that_fails_behind_another_page_is_told_there() {
    let app = recording("audio-calibrate-lost", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let shell = Shell::get(opened.page.ui());
    let shown = Calibration::get(opened.page.ui());
    shown.invoke_ask();
    shown.invoke_start();
    shell.invoke_open_view(Place::Status);
    let worker = &opened.page.audio().calibration.worker;
    assert!(worker.wait(Duration::from_secs(20)));
    main_thread::run();
    opened.settle();
    let told = Status::get(opened.page.ui()).get_notice();
    assert!(told.ends_with('.'), "{told}");
    shell.invoke_open_view(Place::Audio);
    opened.settle();
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
    assert_eq!(shown.get_error(), told, "the panel still says it");
}

#[test]
fn a_calibration_waits_for_the_change_that_waits_for_apply() {
    let app = with_engine("audio-calibrate-blocked", &[]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    opened.believe_armed();
    let can_start = || is_enabled(&opened.item(AccessibleRole::Button, "Calibrer"));
    assert!(can_start());
    let shown = Calibration::get(opened.page.ui());
    shown.invoke_ask();
    opened.settle();
    opened.audio_shown().invoke_add("Spotify.exe".into());
    opened.settle();
    let start = opened.item(AccessibleRole::Button, "Démarrer");
    assert!(!is_enabled(&start));
    shown.invoke_start();
    assert_eq!(shown.get_phase(), CalibrationPhase::Confirm);
    shown.invoke_give_up();
    opened.settle();
    assert!(!can_start());
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    assert!(can_start());
}

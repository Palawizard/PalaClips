use palaclips_app_core::testing::TestApp;
use palaclips_app_core::view::audio::records_own_sounds;
use palaclips_engine::calibrate::AppProposal;
use palaclips_engine::config::AppTrack;
use palaclips_engine::events::EngineState;
use slint::Model;
use slint::platform::{Key, PointerEventButton};
use slint::private_unstable_api::re_exports::{
    AccessibilityAction, AccessibleRole, AccessibleStringProperty, ItemRc,
};

use super::*;
use crate::dialogs;
use crate::testing::{
    Opened, ask_focus, has_focus, inside, is_enabled, main_thread, read_without_a_role,
    state_changed,
};
use crate::ui::{Calibration, CalibrationPhase, Place, Shell, Status};

fn session(name: &str, peak: f32) -> AppSession {
    AppSession {
        exe_name: format!("{name}.exe"),
        app_name: name.into(),
        process_id: 7,
        peak,
    }
}

fn device(id: &str, name: &str, default: bool) -> AudioDevice {
    AudioDevice {
        id: id.into(),
        name: name.into(),
        default,
    }
}

fn record(app: &TestApp, applications: &[&str]) {
    let tracks = applications.iter().map(|name| AppTrack {
        exe_name: format!("{name}.exe"),
        label: (*name).into(),
        enabled: true,
        sync_offset_ms: 0,
    });
    let tracks = tracks.collect();
    app.core
        .update(|settings| settings.engine.audio.app_tracks = tracks)
        .expect("tracks");
}

fn recording(name: &str, applications: &[&str]) -> TestApp {
    let app = TestApp::new(name);
    record(&app, applications);
    app
}

fn with_engine(name: &str, applications: &[&str]) -> TestApp {
    let app = TestApp::with_engine(name);
    record(&app, applications);
    app
}

fn value(item: &ItemRc) -> String {
    let value = item.accessible_string_property(AccessibleStringProperty::Value);
    value.unwrap_or_default().into()
}

fn write(item: &ItemRc, text: &str) {
    item.accessible_action(&AccessibilityAction::SetValue(text.into()));
}

impl Opened {
    fn on_audio(app: &TestApp, sessions: &[AppSession]) -> Self {
        let opened = Self::at(app, Place::Audio);
        opened.work_done();
        opened.page.audio().windows_listed(Ok(Vec::new()));
        opened.page.audio().devices_listed((
            Ok(vec![
                device("a", "Casque", true),
                device("b", "Écran", false),
            ]),
            Ok(vec![device("m", "Micro USB", true)]),
        ));
        opened.hear(sessions);
        opened
    }

    fn hear(&self, sessions: &[AppSession]) {
        let audio = self.page.audio();
        audio.answered(audio.listening.get(), Ok(sessions.to_vec()));
        self.settle();
    }

    fn audio_shown(&self) -> Audio<'_> {
        Audio::get(self.page.ui())
    }

    fn names(&self) -> Vec<String> {
        let tracks = self.audio_shown().get_tracks();
        tracks.iter().map(|track| track.name.into()).collect()
    }

    fn detail(&self, name: &str) -> String {
        let tracks = self.audio_shown().get_tracks();
        let track = tracks.iter().find(|track| track.name == name);
        track.expect("track").detail.into()
    }

    fn track(&self, key: &str) -> AudioTrack {
        let tracks = self.audio_shown().get_tracks();
        let track = tracks.iter().find(|track| track.key == key);
        track.expect("track")
    }

    fn others(&self) -> Vec<String> {
        let candidates = self.audio_shown().get_candidates();
        candidates.iter().map(|found| found.name.into()).collect()
    }

    fn type_over(&self, text: &str) {
        self.hold(&[Key::Control], "a");
        for letter in text.chars() {
            self.press(letter);
        }
    }

    fn assert_on_the_tracks(&self) {
        let focused = self.window().focus_item.borrow().upgrade();
        let focused = focused.expect("focus");
        let list = self.item(AccessibleRole::List, "Pistes");
        let line = self.items(AccessibleRole::ListItem).remove(0);
        assert!(has_focus(self.window(), &list) && focused != line);
    }
}

#[test]
fn the_tracks_are_in_the_order_of_the_file_and_every_control_is_reached() {
    let app = recording("audio-tracks", &["Discord", "Spotify"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.4), session("Steam", 0.0)]);
    assert_eq!(
        opened.names(),
        ["Mix complet", "Micro", "Discord", "Spotify", "Jeu"]
    );
    let tracks: Vec<AudioTrack> = opened.audio_shown().get_tracks().iter().collect();
    let numbers: Vec<&str> = tracks.iter().map(|track| track.number.as_str()).collect();
    assert_eq!(numbers, ["01", "02", "03", "04", "05"]);
    assert_eq!(opened.others(), ["Firefox", "Steam"]);
    assert_eq!(read_without_a_role(opened.window()), Vec::<String>::new());
    assert!(opened.reach_every_control() >= 25);
}

#[test]
fn every_control_of_a_long_list_is_reached_in_a_small_window() {
    let names: Vec<String> = (0..13).map(|index| format!("App{index}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let app = recording("audio-many", &names);
    let opened = Opened::on_audio(&app, &[]);
    opened.resize(900, 600);
    opened.hear(&[session("Firefox", 0.4), session("Steam", 0.0)]);
    assert_ne!(opened.audio_shown().get_many_tracks(), "");
    assert!(opened.reach_every_control() >= 16 * 4);
}

#[test]
fn a_track_that_is_off_has_no_number_and_the_next_ones_move_up() {
    let app = recording("audio-off", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    opened.click_on(AccessibleRole::Switch, "Enregistrer Micro");
    opened.work_done();
    assert!(!app.core.config().audio.record_microphone);
    let tracks: Vec<AudioTrack> = opened.audio_shown().get_tracks().iter().collect();
    let numbers: Vec<&str> = tracks.iter().map(|track| track.number.as_str()).collect();
    assert_eq!(numbers, ["01", "", "02", "03"]);
}

#[test]
fn a_name_is_saved_by_enter_and_escape_brings_the_old_one_back() {
    let app = recording("audio-name", &["Discord"]);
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
    let app = recording("audio-taken", &["Discord", "Spotify"]);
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
    opened.type_over("Musique");
    assert_eq!(opened.track(&key).name_error, "");
    assert_eq!(value(&field), "Musique");
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks[1].label, "Musique");
}

#[test]
fn a_refusal_goes_away_with_the_list_it_answered() {
    let app = recording("audio-refusals", &["Discord", "Spotify"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.0)]);
    opened.resize(1180, 1600);
    let shown = opened.audio_shown();
    let refused = || {
        let of_a_name = shown
            .get_tracks()
            .iter()
            .any(|row| !row.name_error.is_empty());
        (of_a_name, !shown.get_browse_error().is_empty())
    };
    let spotify = || {
        let track = shown.get_tracks().iter().find(|row| row.name == "Spotify");
        track.expect("track").key
    };
    type End = (&'static str, fn(&Audio<'_>));
    let ends: [End; 4] = [
        ("add", |shown| shown.invoke_add("Firefox.exe".into())),
        ("remove", |shown| {
            let tracks = shown.get_tracks();
            let discord = tracks.iter().find(|row| row.name == "Discord");
            shown.invoke_remove(discord.expect("Discord").key);
        }),
        ("discard", |shown| shown.invoke_discard()),
        ("apply", |shown| shown.invoke_apply()),
    ];
    for (name, end) in ends {
        browse(&opened, Some("C:/Apps/spotify.exe"));
        opened.hear(&[session("Firefox", 0.0)]);
        assert_eq!(shown.invoke_rename(spotify(), "micro".into()), "Spotify");
        assert_eq!(refused(), (true, true));
        end(&shown);
        opened.work_done();
        assert_eq!(refused(), (false, false), "{name}");
    }
}

#[test]
fn a_press_on_a_button_saves_what_was_being_typed() {
    let app = recording("audio-press", &["Discord"]);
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

#[test]
fn an_offset_follows_the_arrows_and_stays_within_a_second() {
    let app = recording("audio-offset", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    let offset = || app.core.config().audio.microphone_sync_offset_ms;
    opened.click_on(AccessibleRole::Spinbox, "Décalage de Micro");
    opened.type_over("-120");
    opened.press(Key::UpArrow);
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(offset(), -119);
    opened.type_over("5000");
    opened.press(Key::Tab);
    opened.work_done();
    assert_eq!(offset(), 1000);
    let field = || opened.item(AccessibleRole::Spinbox, "Décalage de Micro");
    assert_eq!(value(&field()), "1000");
    write(&field(), "abc");
    opened.work_done();
    assert_eq!((offset(), value(&field())), (1000, "1000".into()));
    write(&field(), "-40");
    opened.work_done();
    assert_eq!(offset(), -40);
}

#[test]
fn the_devices_are_chosen_and_an_unplugged_one_is_still_shown() {
    let app = recording("audio-devices", &[]);
    app.core
        .update(|settings| {
            settings.engine.audio.desktop_in_full_mix = true;
            settings.engine.audio.microphone_device_id = Some("gone".into());
        })
        .expect("devices");
    let opened = Opened::on_audio(&app, &[]);
    let shown = opened.audio_shown();
    let microphone = opened.item(AccessibleRole::Combobox, "Micro");
    assert_eq!(value(&microphone), "Appareil débranché");
    assert!(!shown.get_own_sounds());
    shown.invoke_pick_output(3);
    shown.invoke_pick_input(1);
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!(audio.output_device_id.as_deref(), Some("b"));
    assert_eq!(audio.microphone_device_id.as_deref(), Some("m"));
    assert!(records_own_sounds(&audio));
    assert!(shown.get_own_sounds());
    assert_eq!(shown.get_inputs().row_count(), 2);
}

#[test]
fn only_the_chosen_device_has_a_mark_in_the_list() {
    let app = recording("audio-device-mark", &[]);
    let opened = Opened::on_audio(&app, &[]);
    opened.click_on(AccessibleRole::Combobox, "Micro");
    let picture = opened.screen.after(1000);
    let is_marked = |device: &str| {
        let row = opened.item(AccessibleRole::ListItem, device);
        let (right, middle) = crate::testing::inside(&row, 1.0, 0.5);
        let (right, middle) = (right as usize, middle as usize);
        let mark =
            (middle - 8..middle + 8).flat_map(|y| (right - 26..right - 10).map(move |x| (x, y)));
        let mut colors = mark.map(|(x, y)| picture[y * crate::testing::WIDTH as usize + x]);
        let first = colors.next();
        colors.any(|color| Some(color) != first)
    };
    assert!(is_marked("Par défaut"));
    assert!(!is_marked("Micro USB"));
}

#[test]
fn an_application_is_added_then_removed_and_the_focus_goes_to_the_tracks() {
    let app = recording("audio-add", &[]);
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
}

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
    assert_ne!(shown.get_warning(), "");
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
    assert_eq!([shown.get_warning(), shown.get_error()], ["", ""]);
    opened.assert_on_the_tracks();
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
    assert_eq!(shown.get_warning(), "");
}

#[test]
fn a_refused_change_is_told_on_the_page_that_took_its_place() {
    let app = recording("audio-refused-away", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    let shell = Shell::get(opened.page.ui());
    let notice = || Status::get(opened.page.ui()).get_notice();
    opened.audio_shown().invoke_set_gain(6);
    opened.work_done();
    assert_ne!(opened.audio_shown().get_error(), "");
    opened.audio_shown().invoke_set_gain(3);
    shell.invoke_open_view(Place::Status);
    assert_eq!(notice(), "");
    opened.work_done();
    assert_ne!(notice(), "");
    shell.invoke_open_view(Place::Audio);
    opened.settle();
    assert_eq!(opened.audio_shown().get_error(), "", "it was told already");
}

#[test]
fn a_list_that_cannot_be_read_says_why_and_marks_nothing_as_missing() {
    let app = recording("audio-lists", &["Discord"]);
    let opened = Opened::at(&app, Place::Audio);
    let (audio, shown) = (opened.page.audio(), opened.audio_shown());
    let refused = || Localized::new("internal_error");
    let missing = || opened.detail("Discord").ends_with("pas lancée");
    assert!(!missing(), "nothing was listed yet");
    audio.devices_listed((Err(refused()), Err(refused())));
    audio.windows_listed(Err(refused()));
    audio.answered(audio.listening.get(), Err(refused()));
    opened.settle();
    assert!(!missing());
    assert_ne!(shown.get_devices_error(), "");
    assert_ne!(shown.get_apps_error(), "");
    assert_eq!(shown.get_no_candidate(), "");
    let microphone = opened.item(AccessibleRole::Combobox, "Micro");
    assert!(!is_enabled(&microphone));
    opened.reach_every_control();

    audio.windows_listed(Ok(Vec::new()));
    opened.hear(&[session("Spotify", 0.5)]);
    assert!(missing());
    assert_eq!(shown.get_apps_error(), "");
    let level = || shown.get_candidate_levels().row_data(0).expect("level");
    assert!(level() > 0.5);
    audio.answered(audio.listening.get(), Err(refused()));
    opened.settle();
    assert_eq!(opened.others(), ["Spotify"]);
    assert_eq!(level(), 0.0, "an old level is not shown as the current one");
    assert_ne!(shown.get_apps_error(), "");
}

#[test]
fn the_sounds_of_the_mix_follow_their_controls() {
    let app = with_engine("audio-mix", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let audio = || app.core.config().audio;
    let (desktop, in_mix) = (audio().desktop_in_full_mix, audio().microphone_in_full_mix);
    opened.click_on(AccessibleRole::Switch, "Mettre tout l'audio du bureau");
    opened.click_on(AccessibleRole::Switch, "Mettre aussi le micro");
    opened.work_done();
    assert_eq!(audio().desktop_in_full_mix, !desktop);
    assert_eq!(audio().microphone_in_full_mix, !in_mix);
    for (typed, kept) in [("6", 6.0), ("50", 20.0), ("-50", -20.0)] {
        opened.click_on(AccessibleRole::Spinbox, "Gain du micro");
        opened.type_over(typed);
        opened.press(Key::Return);
        opened.work_done();
        assert_eq!(audio().microphone_gain_db, kept, "{typed}");
    }
    assert_eq!(opened.audio_shown().get_error(), "");
}

#[test]
fn an_application_with_a_window_but_no_sound_is_offered_too() {
    let app = recording("audio-window-only", &["Steam"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.4)]);
    assert!(opened.detail("Steam").ends_with("pas lancée"));
    let window = |name: &str, process_id| TargetInfo::Window {
        exe_name: format!("{name}.exe"),
        app_name: name.into(),
        title: name.into(),
        process_id,
        width: 1280,
        height: 720,
        minimized: false,
    };
    let audio = opened.page.audio();
    audio.windows_listed(Ok(vec![window("Steam", 8), window("Notepad", 9)]));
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
fn the_applications_are_listened_to_only_while_the_page_is_seen() {
    let app = recording("audio-listen", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let audio = opened.page.audio();
    assert!(audio.timer.running());
    audio.set_rate(LevelRate::Off);
    assert!(!audio.timer.running());
    opened.work_done();
    assert!(!audio.timer.running());
    audio.set_rate(LevelRate::Background);
    opened.work_done();
    assert!(audio.timer.running());
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.work_done();
    assert!(!audio.timer.running());
}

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
    let app = recording("audio-proposals", &["Discord"]);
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
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!(audio.microphone_sync_offset_ms, -420);
    assert_eq!(audio.app_tracks[0].sync_offset_ms, 12);
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
    opened.assert_focus(AccessibleRole::Button, "Recalibrer");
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
    assert_ne!(Status::get(opened.page.ui()).get_notice(), "");
    shell.invoke_open_view(Place::Audio);
    opened.settle();
    assert_eq!(shown.get_phase(), CalibrationPhase::Idle);
    assert_ne!(shown.get_error(), "", "the panel still says it");
}

#[test]
fn a_calibration_waits_for_the_change_that_waits_for_apply() {
    let app = with_engine("audio-calibrate-blocked", &[]);
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    opened.believe_armed();
    let can_start = || is_enabled(&opened.item(AccessibleRole::Button, "Calibrer"));
    assert!(can_start());
    opened.audio_shown().invoke_add("Spotify.exe".into());
    opened.settle();
    assert!(!can_start());
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    assert!(can_start());
}

fn browse(opened: &Opened, picked: Option<&str>) {
    dialogs::PICKED.set(picked.map(Into::into));
    opened.click_on(AccessibleRole::Button, "Parcourir");
    opened.work_done();
}

#[test]
fn an_application_picked_from_its_file_gets_its_track() {
    let app = recording("audio-browse", &["Discord"]);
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
    let app = recording("audio-browse-refused", &[]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.0)]);
    dialogs::REFUSED.set(Some(Localized::new("internal_error")));
    browse(&opened, Some("C:/Apps/Mumble.exe"));
    assert!(app.core.config().audio.app_tracks.is_empty());
    assert_ne!(opened.audio_shown().get_browse_error(), "");
    browse(&opened, Some("C:/Apps/Mumble.exe"));
    opened.work_done();
    assert_eq!(app.core.config().audio.app_tracks.len(), 1);
    assert_eq!(opened.audio_shown().get_browse_error(), "");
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

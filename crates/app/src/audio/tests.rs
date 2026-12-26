use palaclips_app_core::i18n::LanguageSetting;
use palaclips_app_core::testing::{TestApp, capture_of, capture_started};
use palaclips_app_core::view::audio::records_own_sounds;
use palaclips_engine::calibrate::AppProposal;
use palaclips_engine::config::AppTrack;
use palaclips_engine::events::{EngineState, TrackKind, TrackState};
use slint::Model;
use slint::platform::{Key, PointerEventButton};
use slint::private_unstable_api::re_exports::{
    AccessibilityAction, AccessibleRole, AccessibleStringProperty, ItemRc,
};

use super::*;
use crate::dialogs;
use crate::testing::{
    Opened, ask_focus, has_focus, inside, is_enabled, main_thread, read_without_a_role, session,
    state_changed, window_of,
};
use crate::ui::{Calibration, CalibrationPhase, Place, Shell, Status};

mod apps;
mod calibration;
mod game;
mod names;
mod replay;
mod tuning;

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

fn browse(opened: &Opened, picked: Option<&str>) {
    dialogs::PICKED.set(picked.map(Into::into));
    opened.click_on(AccessibleRole::Button, "Parcourir");
    opened.work_done();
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

    fn unfold_the_track(&self, name: &str) {
        self.click_on(
            AccessibleRole::Button,
            &format!("Régler le décalage de {name}"),
        );
    }

    fn unfold_the_microphone(&self) {
        self.click_on(
            AccessibleRole::Button,
            "Régler le décalage et le gain de Micro",
        );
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
    opened.assert_every_language_fits(&app);
}

#[test]
fn a_track_that_is_off_has_no_number_and_the_next_ones_move_up() {
    let app = with_engine("audio-off", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    opened.click_on(AccessibleRole::Switch, "Enregistrer Micro");
    opened.work_done();
    assert!(!app.core.config().audio.record_microphone);
    let tracks: Vec<AudioTrack> = opened.audio_shown().get_tracks().iter().collect();
    let numbers: Vec<&str> = tracks.iter().map(|track| track.number.as_str()).collect();
    assert_eq!(numbers, ["01", "", "02", "03"]);
}

#[test]
fn an_offset_follows_the_arrows_and_stays_within_a_second() {
    let app = with_engine("audio-offset", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    let offset = || app.core.config().audio.microphone_sync_offset_ms;
    opened.unfold_the_microphone();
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
    let app = with_engine("audio-devices", &[]);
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
    opened.pick("Source de l'audio du bureau", "Écran");
    opened.pick("Micro", "Micro USB");
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!(audio.output_device_id.as_deref(), Some("b"));
    assert_eq!(audio.microphone_device_id.as_deref(), Some("m"));
    assert!(records_own_sounds(&audio));
    assert!(shown.get_own_sounds());
    assert_eq!(shown.get_inputs().row_count(), 2);
    opened.assert_focus(AccessibleRole::Combobox, "Micro");
    opened.press(Key::UpArrow);
    opened.work_done();
    assert_eq!(app.core.config().audio.microphone_device_id, None);
    opened.press(Key::DownArrow);
    opened.work_done();
    let microphone = app.core.config().audio.microphone_device_id;
    assert_eq!(microphone.as_deref(), Some("m"));
}

#[test]
fn an_opened_page_reads_the_devices_the_windows_and_the_sounds() {
    let app = recording("audio-opened", &[]);
    let opened = Opened::at(&app, Place::Audio);
    opened.work_done();
    let audio = opened.page.audio();
    let state = audio.state.borrow();
    assert!(state.outputs.is_known() && state.inputs.is_known());
    assert!(state.apps.are_known());
    assert!(audio.timer.running());
}

#[test]
fn the_tracks_have_their_name_in_the_language_of_the_app() {
    let app = with_engine("audio-english", &[]);
    app.core
        .set_language(LanguageSetting::En)
        .expect("language");
    let opened = Opened::on_audio(&app, &[session("Spotify", 0.4)]);
    assert_eq!(opened.names(), ["Full mix", "Mic", "Game"]);
    opened.believe_armed();
    opened.audio_shown().invoke_add("Spotify.exe".into());
    opened.settle();
    assert_ne!(opened.footer().get_warning(), "");
    assert_eq!(opened.names(), ["Full mix", "Mic", "Spotify", "Game"]);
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
fn a_list_opens_on_its_choice_with_its_rows_already_in_place() {
    let app = recording("audio-device-rows", &[]);
    let choose = |id: &str| {
        let id = Some(id.to_owned());
        let chosen = app
            .core
            .update(|settings| settings.engine.audio.microphone_device_id = id);
        chosen.expect("device");
    };
    choose("m");
    let opened = Opened::on_audio(&app, &[]);
    let row = |name: &str| {
        let row = opened.item(AccessibleRole::ListItem, name);
        (inside(&row, 0.0, 0.0).1, inside(&row, 0.0, 1.0).1)
    };
    let stays = |name: &str| {
        let at_first = row(name);
        opened.screen.pass(1000);
        assert_eq!(at_first, row(name), "{name}");
        at_first
    };
    opened.click_on(AccessibleRole::Combobox, "Micro");
    let place = stays("Micro USB");
    opened.press(Key::UpArrow);
    assert_eq!(stays("Micro USB"), place);
    opened.press(Key::Escape);
    let devices = (0..60).map(|at| device(&format!("d{at}"), &format!("Entrée {at}."), false));
    let audio = opened.page.audio();
    audio.devices_listed((Ok(Vec::new()), Ok(devices.collect())));
    choose("d59");
    audio.refresh();
    opened.settle();
    opened.click_on(AccessibleRole::Combobox, "Micro");
    let menu = opened.item(AccessibleRole::List, "Micro");
    let (top, bottom) = (inside(&menu, 0.0, 0.0).1, inside(&menu, 0.0, 1.0).1);
    let shown = |(start, end): (f32, f32)| start >= top && end <= bottom;
    assert!(shown(stays("Entrée 59.")));
    assert!(!shown(row("Par défaut")));
    opened.press(Key::Home);
    assert!(shown(stays("Par défaut")));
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
    let why = "Erreur interne de PalaClips : relance l'application.";
    assert_eq!(
        [shown.get_devices_error(), shown.get_apps_error()],
        [why; 2]
    );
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
    assert_eq!(shown.get_apps_error(), why);
}

#[test]
fn a_device_plugged_in_behind_the_window_is_listed_when_it_comes_back() {
    let app = recording("audio-plugged", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let inputs = || opened.audio_shown().get_inputs().row_count();
    let audio = opened.page.audio();
    audio.windows_listed(Ok(vec![window_of("Steam", 8)]));
    opened.settle();
    assert_eq!((inputs(), opened.others()), (2, vec!["Steam".into()]));
    window::follow_rate(&opened.page, LevelRate::Background);
    opened.work_done();
    assert_eq!((inputs(), opened.others()), (2, vec!["Steam".into()]));
    window::follow_rate(&opened.page, LevelRate::Focused);
    opened.work_done();
    let read_again = (inputs(), opened.others());
    assert_eq!(read_again, (1, vec![]), "a test has nothing to list");
}

#[test]
fn the_track_of_the_game_says_which_one_it_follows() {
    let app = recording("audio-followed", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    assert_eq!(opened.detail("Jeu"), "Suit le jeu au premier plan");
    let tracks = [
        ("Mix complet", TrackKind::Mix),
        ("Micro", TrackKind::Microphone),
        ("Discord", TrackKind::Application),
        ("Jeu", TrackKind::Game),
    ];
    app.receive(capture_of(app.core.config(), &tracks));
    let followed = EngineEvent::TrackChanged {
        track: 3,
        title: "Jeu".into(),
        state: TrackState::Capturing,
        source: Some("Arena.exe".into()),
    };
    app.receive(followed.clone());
    opened.believe_armed();
    opened.receive(followed);
    assert_eq!(opened.detail("Jeu"), "Suit : Arena");
    assert!(!opened.detail("Discord").starts_with("Suit"));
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
    opened.unfold_the_microphone();
    for (typed, kept) in [("6", 6.0), ("50", 20.0), ("-50", -20.0)] {
        opened.click_on(AccessibleRole::Spinbox, "Gain du micro");
        opened.type_over(typed);
        opened.press(Key::Return);
        opened.work_done();
        assert_eq!(audio().microphone_gain_db, kept, "{typed}");
    }
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn the_applications_are_listened_to_only_while_the_page_is_seen() {
    let app = recording("audio-listen", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let audio = opened.page.audio();
    let follow = |rate| {
        window::follow_rate(&opened.page, rate);
        opened.work_done();
        audio.timer.running()
    };
    let late = |asked| {
        audio.answered(asked, Ok(vec![session("Firefox", 0.4)]));
        audio.timer.running()
    };
    assert!(audio.timer.running());
    let asked = audio.listening.get();
    assert!(!follow(LevelRate::Off));
    assert!(!late(asked), "the answer comes after the last question");
    assert!(follow(LevelRate::Background));
    assert_eq!(audio.timer.interval(), Duration::from_secs(2));
    assert!(follow(LevelRate::Focused));
    assert_eq!(audio.timer.interval(), Duration::from_millis(100));
    let asked = audio.listening.get();
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.work_done();
    assert!(!audio.timer.running());
    assert!(!late(asked));
}

#[test]
fn escape_in_a_number_brings_back_the_one_in_use() {
    let app = recording("audio-offset-escape", &[]);
    let opened = Opened::on_audio(&app, &[]);
    opened.unfold_the_microphone();
    opened.click_on(AccessibleRole::Spinbox, "Décalage de Micro");
    let field = || opened.item(AccessibleRole::Spinbox, "Décalage de Micro");
    let before = value(&field());
    opened.type_over("75");
    assert_eq!(value(&field()), "75");
    opened.press(Key::Escape);
    assert_eq!(value(&field()), before);
    opened.press(Key::Tab);
    opened.work_done();
    assert_eq!(app.core.config().audio.microphone_sync_offset_ms, 0);
}

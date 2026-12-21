use std::cell::Cell;

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::private_unstable_api::re_exports::{
    AccessibleRole, AccessibleStringProperty, ItemRc, WindowInner,
};
use slint::{LogicalPosition, ModelRc, VecModel};

use super::*;
use crate::testing::{
    ask_focus, has_focus, is_whole, label, read_below, read_in, read_without_a_role,
};
use crate::ui::Texts;

const ALERTS: [&str; 4] = [
    "disk_almost_full",
    "record_encoder_cpu",
    "clip_too_short",
    "replay_stopped",
];

fn with_role(window: &WindowInner, role: AccessibleRole) -> Vec<ItemRc> {
    let read = read_in(window).into_iter();
    read.filter(|item| item.accessible_role() == role).collect()
}

fn row(window: &WindowInner, start: &str) -> ItemRc {
    let mut read = read_in(window).into_iter();
    read.find(|item| label(item).starts_with(start))
        .unwrap_or_else(|| panic!("nothing is read as {start}"))
}

fn is_enabled(item: &ItemRc) -> bool {
    let enabled = item.accessible_string_property(AccessibleStringProperty::Enabled);
    enabled.is_none_or(|enabled| enabled == "true")
}

fn page_with(app: &TestApp, track_count: usize, clip_count: usize) -> (Rc<StatusPage>, Screen) {
    let (page, screen) = page_on_screen(app);
    page.ui.show().expect("show");
    let mut capture = every_event().remove(0);
    let EngineEvent::CaptureStarted { tracks, .. } = &mut capture else {
        panic!("capture expected");
    };
    *tracks = tracks.iter().cloned().cycle().take(track_count).collect();
    receive(app, &page, capture);
    let cards = (0..clip_count).map(|index| {
        let clip = clip(&format!("clip-{index}.mp4"), None);
        (clip, Thumbnail::Read(None))
    });
    page.library_loaded(Ok(cards.collect()), None);
    screen.send(WindowEvent::WindowActiveChanged(true));
    screen.after(1000);
    (page, screen)
}

#[test]
fn a_screen_reader_can_give_the_focus_to_every_control() {
    let app = TestApp::new("page-screen-reader");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    for event in every_event() {
        receive(&app, &page, event);
    }
    let card = (clip("clip.mp4", None), Thumbnail::Read(None));
    page.library_loaded(Ok(vec![card]), None);
    screen.after(1000);

    let window = WindowInner::from_pub(page.ui.window());
    let items = with_role(window, AccessibleRole::ListItem);
    let said = "two tracks, one alert, one clip, the buffer, the countdown and the recording";
    assert_eq!(items.len(), 7, "{said}");
    for control in items
        .iter()
        .chain(&with_role(window, AccessibleRole::Button))
    {
        assert!(ask_focus(window, control), "{}", label(control));
    }
}

#[test]
fn everything_read_on_the_page_has_a_role() {
    let app = TestApp::new("page-roles");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    let window = WindowInner::from_pub(page.ui.window());
    let stray = |width| {
        screen.resize(width, 1600);
        read_without_a_role(window)
    };
    let nothing: Vec<String> = Vec::new();
    page.library_loaded(Ok(Vec::new()), None);
    assert_eq!(stray(1180), nothing, "without a clip");
    for event in every_event() {
        receive(&app, &page, event);
    }
    let card = (clip("clip.mp4", None), Thumbnail::Read(None));
    page.library_loaded(Ok(vec![card]), None);
    Status::get(&page.ui).invoke_toggle_performance();
    assert!(Status::get(&page.ui).get_performance_open());
    for width in [1180, 900] {
        assert_eq!(stray(width), nothing, "{width} px");
    }
}

#[test]
fn a_button_answers_the_keys_once_and_only_while_it_is_enabled() {
    let app = TestApp::new("page-keys");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    screen.after(0);
    let window = WindowInner::from_pub(page.ui.window());
    let save = with_role(window, AccessibleRole::Button)
        .into_iter()
        .find(|button| label(button).contains("Alt+F10"))
        .expect("save button");
    let saves = Rc::new(Cell::new(0));
    let counted = saves.clone();
    Status::get(&page.ui).on_save(move || counted.set(counted.get() + 1));
    let press = |key: Key| screen.send(WindowEvent::KeyPressed { text: key.into() });

    assert!(!is_enabled(&save), "nothing to save without a replay");
    assert!(ask_focus(window, &save));
    press(Key::Return);
    press(Key::Space);
    assert_eq!(saves.get(), 0);

    let armed = EngineEvent::StateChanged {
        state: EngineState::ReplayArmed,
    };
    receive(&app, &page, armed);
    screen.after(0);
    assert!(is_enabled(&save) && has_focus(window, &save));
    press(Key::Return);
    assert_eq!(saves.get(), 1);
    press(Key::Space);
    assert_eq!(saves.get(), 2);
    screen.send(WindowEvent::KeyPressRepeated {
        text: Key::Return.into(),
    });
    assert_eq!(saves.get(), 2, "a held key saves again");
}

#[test]
fn closing_alerts_with_the_keys_leads_to_the_next_one_then_to_the_tracks() {
    let app = TestApp::new("page-close-alerts");
    let (page, screen) = page_with(&app, 2, 0);
    for code in ["disk_almost_full", "clip_too_short"] {
        receive(&app, &page, alert(code));
    }
    screen.after(1000);
    let window = WindowInner::from_pub(page.ui.window());
    Texts::get(&page.ui).on_find(|key, _| key);
    screen.after(0);
    let named = |name: &str| {
        let buttons = with_role(window, AccessibleRole::Button).into_iter();
        buttons
            .filter(|button| label(button) == name)
            .collect::<Vec<_>>()
    };
    let enter = || {
        let text: SharedString = Key::Return.into();
        screen.send(WindowEvent::KeyPressed { text: text.clone() });
        screen.send(WindowEvent::KeyReleased { text });
        screen.after(1000);
    };
    assert_eq!(named("alerts.dismiss").len(), 2);
    assert!(ask_focus(window, &named("alerts.dismiss")[0]));
    enter();
    let left = named("alerts.dismiss");
    assert_eq!(left.len(), 1);
    assert!(has_focus(window, &left[0]), "the next alert");
    enter();
    assert!(named("alerts.dismiss").is_empty());
    assert!(has_focus(window, &named("roster.edit")[0]), "the tracks");
}

#[test]
fn a_disabled_button_shows_the_focus_of_a_screen_reader_but_ignores_the_mouse() {
    let app = TestApp::new("page-disabled");
    let (page, screen) = page_on_screen(&app);
    page.ui.show().expect("show");
    let window = WindowInner::from_pub(page.ui.window());
    let rest = screen.after(1000);
    let save = with_role(window, AccessibleRole::Button)
        .into_iter()
        .find(|button| label(button).contains("Alt+F10"))
        .expect("save button");
    assert!(!is_enabled(&save));
    let corner = save.map_to_window(save.geometry().origin);
    let position = LogicalPosition::new(corner.x + 8.0, corner.y + 8.0);
    let button = PointerEventButton::Left;
    screen.send(WindowEvent::PointerPressed { position, button });
    screen.send(WindowEvent::PointerReleased { position, button });
    screen.send(WindowEvent::PointerExited);
    assert!(!has_focus(window, &save), "the mouse focused the button");
    assert!(screen.after(1000) == rest);
    assert!(ask_focus(window, &save));
    assert!(screen.after(1000) != rest, "no focus ring");
}

#[test]
fn tab_stops_on_every_enabled_control_and_never_on_a_line_to_read() {
    let app = TestApp::new("page-tab");
    let (page, screen) = page_with(&app, 3, 2);
    for code in ALERTS {
        receive(&app, &page, alert(code));
    }
    screen.after(1000);
    let window = WindowInner::from_pub(page.ui.window());
    let tab = || {
        screen.send(WindowEvent::KeyPressed {
            text: Key::Tab.into(),
        });
        let read = read_in(window);
        let focused = read.iter().position(|item| has_focus(window, item));
        focused.expect("Tab leaves the page")
    };
    let read = read_in(window);
    let is_stop = |item: &ItemRc| match item.accessible_role() {
        AccessibleRole::Button => is_enabled(item),
        AccessibleRole::ListItem => label(item).contains("00:01"),
        _ => false,
    };
    let wanted: Vec<usize> = (0..read.len()).filter(|at| is_stop(&read[*at])).collect();
    let first = tab();
    let mut stops = vec![first];
    while let at = tab()
        && at != first
    {
        assert!(stops.len() < read.len(), "Tab never comes back");
        stops.push(at);
    }
    stops.sort_unstable();
    let names = |stops: &[usize]| stops.iter().map(|at| label(&read[*at])).collect::<Vec<_>>();
    assert_eq!(names(&stops), names(&wanted));

    let track = row(window, "01 ");
    assert!(ask_focus(window, &track));
    assert!(is_stop(&read[tab()]), "Tab after a track");
}

#[test]
fn a_track_says_its_state_and_where_its_sound_comes_from() {
    let app = TestApp::new("page-track-name");
    let (page, screen) = page_with(&app, 2, 0);
    let window = WindowInner::from_pub(page.ui.window());
    for state in [TrackState::Silent, TrackState::Unavailable] {
        let changed = EngineEvent::TrackChanged {
            track: 1,
            title: "Micro".into(),
            state,
            source: Some("USB microphone".into()),
        };
        receive(&app, &page, changed);
        screen.after(0);
        let status = Status::get(&page.ui);
        let shown = status.get_tracks().row_data(1).expect("microphone");
        let peak = status.get_peaks().row_data(1).expect("peak");
        let peak_word = Texts::get(&page.ui).invoke_t("roster.peak".into());
        assert!(!shown.state.is_empty() && !shown.source.is_empty());
        assert_eq!(
            label(&row(window, "02 ")),
            format!(
                "02 {}, {peak_word} {peak}, {}, {}",
                shown.title, shown.state, shown.source
            )
        );
    }
}

#[test]
fn the_peaks_are_said_less_often_than_they_are_shown() {
    let app = TestApp::new("page-peak-pace");
    let (page, _screen) = page_with(&app, 2, 0);
    Motion::get(&page.ui).set_allowed(false);
    let status = Status::get(&page.ui);
    let hear = |level: f32| {
        page.receive(&EngineEvent::AudioLevels {
            levels: vec![level, level],
        });
        page.step_meters();
        let first = |peaks: ModelRc<SharedString>| peaks.row_data(0).expect("peak");
        (first(status.get_peaks()), first(status.get_spoken_peaks()))
    };
    page.state.borrow_mut().spoken_at = None;
    let (shown, said) = hear(0.5);
    assert_eq!(shown, said);
    let (louder, still_said) = hear(1.0);
    assert_ne!(louder, shown);
    assert_eq!(still_said, said);
    page.state.borrow_mut().spoken_at = Instant::now().checked_sub(SPOKEN_PEAKS);
    let (shown, said) = hear(1.0);
    assert_eq!((&shown, &said), (&louder, &louder));

    let stopped = EngineEvent::StateChanged {
        state: EngineState::Idle,
    };
    page.receive(&stopped);
    page.step_meters();
    let silent = status.get_peaks().row_data(0).expect("peak");
    assert_ne!(silent, louder);
    assert_eq!(status.get_spoken_peaks().row_data(0), Some(silent));
}

#[test]
fn a_track_under_the_screen_reader_keeps_its_peak_until_it_leaves() {
    let app = TestApp::new("page-spoken-peak");
    let (page, screen) = page_with(&app, 2, 0);
    let peak_is = |peak: &str| {
        let peaks: Vec<SharedString> = vec![peak.into(); 2];
        Status::get(&page.ui).set_spoken_peaks(ModelRc::new(VecModel::from(peaks)));
        screen.after(0);
    };
    let window = WindowInner::from_pub(page.ui.window());
    peak_is("-10 dB");
    let (mix, microphone) = (row(window, "01 "), row(window, "02 "));
    assert!(label(&mix).contains("-10 dB"), "{}", label(&mix));

    assert!(ask_focus(window, &mix));
    peak_is("-20 dB");
    assert!(label(&mix).contains("-10 dB"), "{}", label(&mix));
    let other = label(&microphone);
    assert!(other.contains("-20 dB"), "{other}");

    assert!(ask_focus(window, &microphone));
    screen.after(0);
    assert!(label(&mix).contains("-20 dB"), "{}", label(&mix));

    let tracks = Status::get(&page.ui).get_tracks();
    let mut renamed = tracks.row_data(1).expect("microphone");
    renamed.title = "Discord".into();
    peak_is("-30 dB");
    tracks.set_row_data(1, renamed);
    screen.after(0);
    let other = label(&microphone);
    assert!(
        other.contains("Discord") && other.contains("-30 dB"),
        "{other}"
    );
}

fn walk(window: &WindowInner, screen: &Screen) -> usize {
    let read = read_in(window).into_iter();
    let stops: Vec<ItemRc> = read
        .filter(|item| {
            [AccessibleRole::ListItem, AccessibleRole::Button].contains(&item.accessible_role())
        })
        .collect();
    let there_and_back = stops.iter().chain(stops.iter().rev());
    for (step, stop) in there_and_back.enumerate() {
        let name = label(stop);
        assert!(ask_focus(window, stop), "step {step}: {name} is refused");
        screen.after(30);
        assert!(is_whole(window, stop), "step {step}: {name} is cut");
    }
    stops.len()
}

#[test]
fn a_screen_reader_walks_through_a_list_longer_than_the_window() {
    let app = TestApp::new("page-walk");
    let (page, screen) = page_with(&app, 60, 0);
    assert!(walk(WindowInner::from_pub(page.ui.window()), &screen) > 60);
}

fn walk_in_a_small_window(name: &str, width: u32, height: u32) {
    let app = TestApp::new(name);
    let (page, screen) = page_with(&app, 20, 8);
    for code in ALERTS {
        receive(&app, &page, alert(code));
    }
    let window = WindowInner::from_pub(page.ui.window());
    for performance_open in [false, true] {
        if performance_open {
            Status::get(&page.ui).invoke_toggle_performance();
        }
        assert_eq!(
            Status::get(&page.ui).get_performance_open(),
            performance_open
        );
        screen.resize(width, height);
        assert!(walk(window, &screen) > ALERTS.len() + 20 + 8);
    }
}

#[test]
fn a_screen_reader_sees_every_line_whole_at_1180_by_760() {
    walk_in_a_small_window("page-walk-1180-760", 1180, 760);
}

#[test]
fn a_screen_reader_sees_every_line_whole_at_1180_by_600() {
    walk_in_a_small_window("page-walk-1180-600", 1180, 600);
}

#[test]
fn a_screen_reader_sees_every_line_whole_at_900_by_600() {
    walk_in_a_small_window("page-walk-900-600", 900, 600);
}

#[test]
fn a_track_out_of_view_does_not_pull_the_page_back() {
    let app = TestApp::new("page-return");
    let (page, screen) = page_with(&app, 60, 0);
    let top = screen.after(1000);
    let window = WindowInner::from_pub(page.ui.window());
    let track = row(window, "01 ");
    let corner = track.map_to_window(track.geometry().origin);
    let position = LogicalPosition::new(corner.x + 300.0, corner.y + 4.0);
    let button = PointerEventButton::Left;
    let scroll = || {
        screen.send(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y: -900.0,
        });
        screen.send(WindowEvent::PointerExited);
        screen.after(1000)
    };
    let come_back = || {
        for active in [false, true] {
            screen.send(WindowEvent::WindowActiveChanged(active));
        }
        screen.after(1000)
    };

    screen.send(WindowEvent::PointerPressed { position, button });
    screen.send(WindowEvent::PointerReleased { position, button });
    assert!(!has_focus(window, &track), "the mouse focused the track");
    let scrolled = scroll();
    assert!(top != scrolled, "the tracks did not scroll");
    let size = page.ui.window().size().to_logical(1.0);
    screen.send(WindowEvent::Resized { size });
    assert!(scrolled == come_back(), "the page moved");

    screen.send(WindowEvent::KeyPressed {
        text: Key::Home.into(),
    });
    assert!(top == screen.after(1000), "the page lost its keys");
    assert!(ask_focus(window, &track));
    assert!(scroll() == come_back(), "the page moved back to the track");
}

#[test]
fn an_alert_that_goes_away_alone_gives_its_focus_to_the_next_one() {
    let app = TestApp::new("page-alert-gone");
    let (page, screen) = page_with(&app, 2, 0);
    for code in ["disk_almost_full", "clip_too_short"] {
        receive(&app, &page, alert(code));
    }
    screen.after(1000);
    let window = WindowInner::from_pub(page.ui.window());
    Texts::get(&page.ui).on_find(|key, _| key);
    screen.after(0);
    let lines = || {
        let codes = Status::get(&page.ui).get_alerts();
        let texts: Vec<SharedString> = codes.iter().map(|row| row.text).collect();
        let items = with_role(window, AccessibleRole::ListItem).into_iter();
        items
            .filter(|item| texts.contains(&label(item).into()))
            .collect::<Vec<_>>()
    };
    let clear = |code| {
        receive(&app, &page, EngineEvent::AlertCleared { code });
        screen.after(1000);
    };
    let close = |at: usize| {
        let buttons = read_below(&lines()[at]).into_iter();
        let mut buttons = buttons.filter(|item| item.accessible_role() == AccessibleRole::Button);
        buttons.next_back().expect("close button")
    };
    assert!(ask_focus(window, &lines()[0]));
    screen.after(1);
    screen.send(WindowEvent::WindowActiveChanged(false));
    screen.after(1);
    clear("disk_almost_full");
    screen.send(WindowEvent::WindowActiveChanged(true));
    screen.after(1);
    assert_eq!(lines().len(), 1);
    assert!(has_focus(window, &close(0)), "the alert left");
    clear("clip_too_short");
    assert!(has_focus(window, &row(window, "roster.edit")), "the tracks");

    receive(&app, &page, alert("disk_almost_full"));
    screen.after(1000);
    clear("disk_almost_full");
    assert!(
        has_focus(window, &row(window, "roster.edit")),
        "the focus was not on it"
    );
}

#[test]
fn a_clip_that_goes_away_gives_its_focus_to_the_next_one() {
    let app = TestApp::new("page-clip-gone");
    let (page, screen) = page_with(&app, 2, 3);
    let window = WindowInner::from_pub(page.ui.window());
    let cards = || {
        let items = with_role(window, AccessibleRole::ListItem).into_iter();
        items
            .filter(|item| label(item).contains("00:01"))
            .collect::<Vec<_>>()
    };
    assert!(ask_focus(window, &cards()[2]));
    screen.after(1);
    let left = ["clip-0.mp4", "clip-1.mp4"].map(|path| (clip(path, None), Thumbnail::Read(None)));
    page.library_loaded(Ok(left.into()), None);
    screen.after(1000);
    assert_eq!(cards().len(), 2);
    assert!(has_focus(window, &cards()[1]));
    page.focus_clip("clip-0.mp4");
    screen.after(1);
    assert!(has_focus(window, &cards()[0]));
}

#[test]
fn a_running_value_under_the_screen_reader_waits_until_it_is_left() {
    let app = TestApp::new("page-running-value");
    let (page, screen) = page_with(&app, 2, 0);
    let window = WindowInner::from_pub(page.ui.window());
    let status = Status::get(&page.ui);
    let runs = |buffered: &str| {
        let mut replay = status.get_replay();
        replay.buffered = buffered.into();
        status.set_replay(replay);
        screen.after(1);
    };
    runs("00:10");
    let buffer = row(window, "00:10 /");
    assert!(ask_focus(window, &buffer));
    runs("00:11");
    assert!(label(&buffer).starts_with("00:10"), "{}", label(&buffer));
    assert!(ask_focus(window, &row(window, "01 ")));
    runs("00:12");
    assert!(label(&buffer).starts_with("00:12"), "{}", label(&buffer));
}

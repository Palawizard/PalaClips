use std::sync::mpsc::channel;

use palaclips_app_core::testing::{TestApp, capture_of, capture_started};
use palaclips_app_core::view::config_draft::Save;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::{EngineEvent, EngineState};
use slint::platform::Key;
use slint::private_unstable_api::re_exports::{AccessibleRole, AccessibleStringProperty};
use slint::{Model, SharedPixelBuffer};

use super::*;
use crate::testing::{Opened, ask_focus, has_focus, label, state_changed, window_of};
use crate::ui::{Place, Shell};

mod draft;
mod previews;

fn monitor(device: &str, primary: bool) -> TargetInfo {
    TargetInfo::Monitor {
        device_name: device.into(),
        monitor_path: None,
        name: format!("Écran {device}"),
        width: 1920,
        height: 1080,
        refresh_rate: 60,
        primary,
    }
}

fn desktop(windows: u32) -> Vec<TargetInfo> {
    let screens = [monitor("un", true), monitor("deux", false)];
    let windows = (0..windows).map(|index| window_of(&format!("app{index}"), index + 1));
    screens.into_iter().chain(windows).collect()
}

impl CapturePage {
    pub fn believe_listed(&self, targets: Result<Vec<TargetInfo>, Localized>) {
        let request = self.state.borrow_mut().ask();
        self.listed(request, targets);
    }
}

impl Opened {
    fn on_capture(app: &TestApp, targets: Vec<TargetInfo>) -> Self {
        let opened = Self::at(app, Place::Capture);
        opened.work_done();
        opened.list(Ok(targets));
        opened
    }

    fn list(&self, targets: Result<Vec<TargetInfo>, Localized>) {
        self.page.capture().believe_listed(targets);
        self.work_done();
    }

    fn capture_shown(&self) -> Capture<'_> {
        Capture::get(self.page.ui())
    }

    fn windows(&self) -> Vec<CaptureCard> {
        self.capture_shown().get_windows().iter().collect()
    }

    fn ids(&self) -> Vec<u32> {
        let state = self.page.capture().state.borrow();
        let running = state.previews.running();
        running.filter_map(|(_, id)| id).collect()
    }

    fn previews_that_run(&self) -> usize {
        let (sender, count) = channel();
        let count_them = move |_: &AppCore| sender.send(system::running_from_this_thread()).ok();
        self.page.worker().run(count_them, |_| {});
        count.recv().expect("count")
    }

    fn asked(&self, key: &str) -> Asked {
        let state = self.page.capture().state.borrow();
        let mut running = state.previews.running();
        let found = running.find(|(asked, _)| asked.key == key);
        found.expect("preview").0
    }

    fn show_a_picture(&self, asked: &Asked) {
        let picture = Shown::Picture(SharedPixelBuffer::new(16, 9));
        self.page.capture().previewed(asked, picture);
    }

    pub(crate) fn running(&self) -> Vec<String> {
        let state = self.page.capture().state.borrow();
        let running = state.previews.running();
        let mut keys: Vec<String> = running.map(|(asked, _)| asked.key).collect();
        keys.sort();
        keys
    }
}

#[test]
fn the_screens_and_the_windows_are_cards_and_the_saved_one_is_chosen() {
    let app = TestApp::new("capture-cards");
    let opened = Opened::on_capture(&app, desktop(2));
    let shown = opened.capture_shown();
    let monitors: Vec<CaptureCard> = shown.get_monitors().iter().collect();
    assert_eq!(monitors.len(), 2);
    assert_eq!(monitors[0].label, "Écran un, 1920×1080 · 60 Hz · principal");
    assert!(monitors[0].selected && !monitors[1].selected);
    assert!(!monitors[0].capturing);
    assert_eq!(opened.windows().len(), 2);
    let chosen = opened.item(AccessibleRole::Button, "Écran un");
    let checked = chosen.accessible_string_property(AccessibleStringProperty::Checked);
    assert_eq!(checked, Some("true".into()));
    assert!(opened.reach_every_control() >= 5);
}

#[test]
fn the_card_of_a_window_shows_the_icon_of_its_application() {
    let app = TestApp::new("capture-icons");
    let opened = Opened::on_capture(&app, vec![window_of("Mumble", 41_021)]);
    assert_eq!(crate::desktop::icons_asked(41_021..=41_021), [41_021]);
    assert_eq!(opened.windows()[0].icon.size().width, 0);
    let icon = SharedPixelBuffer::new(16, 16);
    opened.page.icon_read("mumble.exe".into(), Some(icon));
    assert_eq!(opened.windows()[0].icon.size().width, 16);
}

#[test]
fn a_list_that_cannot_be_read_says_why_and_keeps_the_last_cards() {
    let app = TestApp::new("capture-list-error");
    let opened = Opened::on_capture(&app, desktop(2));
    let shown = opened.capture_shown();
    assert_eq!(shown.get_list_error(), "");
    opened.list(Err(Localized::new("internal_error")));
    assert_eq!(
        shown.get_list_error(),
        "Erreur interne de PalaClips : relance l'application."
    );
    assert_eq!(opened.windows().len(), 2);
    assert_eq!(opened.running().len(), 4);
    opened.reach_every_control();
    opened.list(Ok(desktop(1)));
    assert_eq!(shown.get_list_error(), "");
    assert_eq!(opened.running().len(), 3);
}

#[test]
fn the_options_come_after_the_screens_and_the_windows() {
    let app = TestApp::with_engine("capture-order");
    let opened = Opened::on_capture(&app, desktop(2));
    opened.resize(1180, 1200);
    let top = |item: slint::private_unstable_api::re_exports::ItemRc| {
        item.map_to_window(item.geometry().origin).y
    };
    let cards =
        ["Écran un", "Écran deux"].map(|name| top(opened.item(AccessibleRole::Button, name)));
    let options = ["Afficher le curseur", "Bordure jaune de Windows"]
        .map(|name| top(opened.item(AccessibleRole::Switch, name)));
    assert!(
        cards.iter().all(|card| *card < options[0]),
        "{cards:?} {options:?}"
    );
    assert!(options[0] < options[1]);
    opened.press(Key::Home);
    assert!(opened.reach_every_control() > 0);
}

#[test]
fn nothing_is_said_to_be_missing_before_the_first_list() {
    let app = TestApp::new("capture-first-list");
    let opened = Opened::at(&app, Place::Capture);
    assert!(!opened.capture_shown().get_ready());
    let request = opened.page.capture().state.borrow_mut().ask();
    let refused = Err(Localized::new("internal_error"));
    opened.page.capture().listed(request, refused);
    assert!(!opened.capture_shown().get_ready());
    assert_ne!(opened.capture_shown().get_list_error(), "");
}

#[test]
fn the_screens_and_the_windows_are_read_when_the_page_opens_and_when_the_window_comes_back() {
    let app = TestApp::new("capture-listed");
    let opened = Opened::at(&app, Place::Capture);
    opened.work_done();
    assert!(opened.capture_shown().get_ready());
    opened.list(Ok(desktop(2)));
    crate::window::follow_rate(&opened.page, LevelRate::Background);
    opened.work_done();
    assert_eq!(opened.windows().len(), 2);
    crate::window::follow_rate(&opened.page, LevelRate::Focused);
    opened.work_done();
    assert!(opened.windows().is_empty(), "a test has no window to list");
}

#[test]
fn the_answer_to_an_older_question_does_not_replace_the_last_list() {
    let app = TestApp::new("capture-late-list");
    let opened = Opened::on_capture(&app, desktop(2));
    let last = opened.page.capture().state.borrow().request;
    opened.page.capture().listed(last - 1, Ok(desktop(0)));
    assert_eq!(opened.windows().len(), 2);
}

#[test]
fn a_window_that_is_gone_is_not_chosen_and_the_page_says_why() {
    let app = TestApp::with_engine("capture-choose");
    let opened = Opened::on_capture(&app, desktop(2));
    opened.capture_shown().invoke_choose("window:2:app1".into());
    opened.work_done();
    assert_eq!(app.core.config().capture, CaptureTarget::PrimaryMonitor);
    assert!(!opened.windows()[1].selected);
    let why = "Cible de capture introuvable : aucune fenêtre de app1.exe n'est ouverte.";
    assert_eq!(opened.footer().get_error(), why);
}

#[test]
fn a_chosen_screen_that_is_unplugged_has_its_card_and_says_so() {
    let app = TestApp::with_engine("capture-unplugged");
    let chosen = CaptureTarget::Monitor {
        device_name: "trois".into(),
        monitor_path: None,
    };
    app.core
        .update(|settings| settings.engine.capture = chosen.clone())
        .expect("target");
    let opened = Opened::on_capture(&app, desktop(1));
    let screens = opened.capture_shown().get_monitors();
    assert_eq!(screens.row_count(), 3);
    let card = screens.row_data(0).expect("card");
    assert!(card.selected && !card.live);
    assert_eq!(card.label, "Écran choisi, débranché");
    assert_eq!(card.placeholder, "Débranché");
    assert_eq!(opened.previews_that_run(), 3);
    opened.reach_every_control();
}

#[test]
fn a_card_is_chosen_by_a_click_or_by_the_keyboard() {
    let app = TestApp::new("capture-click");
    let opened = Opened::on_capture(&app, desktop(2));
    opened.arm(&app);
    let chosen = || {
        let monitors = opened.capture_shown().get_monitors();
        let cards = monitors.iter().chain(opened.windows());
        let chosen = cards.filter(|card| card.selected);
        chosen.map(|card| card.name.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(chosen(), ["Écran un"]);
    opened.click_on(AccessibleRole::Button, "app1");
    assert_eq!(chosen(), ["app1"]);
    opened.press(Key::LeftArrow);
    opened.assert_focus(AccessibleRole::Button, "app0");
    assert_eq!(chosen(), ["app1"], "an arrow chooses nothing");
    opened.press(Key::Return);
    assert_eq!(chosen(), ["app0"]);
    opened.press(Key::UpArrow);
    opened.press(Key::Space);
    assert_eq!(chosen(), ["Écran un"]);
    assert_eq!(app.core.config().capture, CaptureTarget::PrimaryMonitor);
}

#[test]
fn the_bar_that_opens_does_not_cover_what_was_just_chosen() {
    let app = TestApp::new("capture-under-the-bar");
    let opened = Opened::on_capture(&app, desktop(6));
    opened.resize(900, 600);
    opened.believe_armed();
    for chosen in ["app0", "app3"] {
        opened.click_on(AccessibleRole::Button, chosen);
        assert_ne!(opened.footer().get_warning(), "");
        opened.assert_focus(AccessibleRole::Button, chosen);
        opened.assert_every_language_fits(&app);
        opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
        assert_eq!(opened.footer().get_warning(), "");
    }
}

#[test]
fn a_recording_is_told_apart_from_a_replay_that_only_waits() {
    let app = TestApp::new("capture-recording");
    let opened = Opened::on_capture(&app, desktop(1));
    let shown = opened.capture_shown();
    let states = [
        (EngineState::ReplayArmed, false),
        (EngineState::Recording, true),
    ];
    for (state, recording) in states {
        app.receive(state_changed(state));
        opened.receive(state_changed(state));
        let screen = shown.get_monitors().row_data(0).expect("screen");
        assert!(screen.capturing);
        assert_eq!(shown.get_recording(), recording);
    }
}

#[test]
fn the_badge_moves_once_the_recording_that_goes_on_is_over() {
    let app = TestApp::with_engine("capture-recording-target");
    app.receive(capture_started(&[]));
    let opened = Opened::on_capture(&app, desktop(0));
    opened.receive(state_changed(EngineState::Recording));
    let shown = opened.capture_shown();
    let marks = || -> Vec<(bool, bool)> {
        let monitors = shown.get_monitors();
        let screens = monitors.iter();
        screens
            .map(|card| (card.selected, card.capturing))
            .collect()
    };
    app.core
        .update(|settings| {
            settings.engine.capture = CaptureTarget::Monitor {
                device_name: "deux".into(),
                monitor_path: None,
            };
        })
        .expect("target");
    opened.page.capture().refresh();
    assert_eq!(marks(), [(false, true), (true, false)]);
    app.receive(capture_of(app.core.config(), &[]));
    opened.receive(state_changed(EngineState::Recording));
    assert_eq!(marks(), [(false, false), (true, true)]);
}

#[test]
fn a_window_that_gave_way_to_its_screen_loses_its_badge() {
    let app = TestApp::with_engine("capture-fallback");
    app.core
        .update(|settings| {
            settings.engine.capture = CaptureTarget::Window {
                exe_name: "app0.exe".into(),
                title_hint: None,
            };
        })
        .expect("target");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    for (source, badge) in [("source_window", true), ("source_window_fallback", false)] {
        let mut started = capture_of(app.core.config(), &[]);
        if let EngineEvent::CaptureStarted { source: said, .. } = &mut started {
            *said = Localized::new(source).with("exe", "app0.exe");
        }
        app.receive(started);
        opened.believe_armed();
        assert_eq!(opened.windows()[0].capturing, badge, "{source}");
    }
}

#[test]
fn the_arrows_go_from_a_card_to_its_neighbour_across_the_two_groups() {
    let app = TestApp::new("capture-arrows");
    let opened = Opened::on_capture(&app, desktop(4));
    let focused = |name: &str| opened.assert_focus(AccessibleRole::Button, name);
    let first = opened.item(AccessibleRole::Button, "Écran un");
    assert!(ask_focus(opened.window(), &first));
    opened.settle();
    focused("Écran un");
    opened.press(Key::RightArrow);
    focused("Écran deux");
    opened.press(Key::DownArrow);
    focused("app1");
    opened.press(Key::LeftArrow);
    focused("app0");
    opened.press(Key::UpArrow);
    focused("Écran un");
    assert_eq!(opened.capture_shown().get_tab_stop(), 0);
    opened.press(Key::Tab);
    opened.press(Key::Tab);
    assert!(
        !opened
            .items(AccessibleRole::Button)
            .iter()
            .any(|card| has_focus(opened.window(), card) && label(card).starts_with("app"))
    );
}

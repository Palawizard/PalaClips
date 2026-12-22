use palaclips_app_core::testing::{TestApp, capture_started};
use palaclips_app_core::view::config_draft::Save;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::engine::LevelRate;
use slint::platform::Key;
use slint::private_unstable_api::re_exports::{AccessibleRole, AccessibleStringProperty};
use slint::{Model, SharedPixelBuffer};

use super::*;
use crate::testing::{Opened, ask_focus, has_focus, label, state_changed};
use crate::ui::{Place, Shell};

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

fn window(title: &str, process_id: u32) -> TargetInfo {
    TargetInfo::Window {
        exe_name: format!("{title}.exe"),
        app_name: title.into(),
        title: title.into(),
        process_id,
        width: 1280,
        height: 720,
        minimized: false,
    }
}

fn desktop(windows: u32) -> Vec<TargetInfo> {
    let screens = [monitor("un", true), monitor("deux", false)];
    let windows = (0..windows).map(|index| window(&format!("app{index}"), index + 1));
    screens.into_iter().chain(windows).collect()
}

impl Opened {
    fn on_capture(app: &TestApp, targets: Vec<TargetInfo>) -> Self {
        let opened = Self::at(app, Place::Capture);
        opened.work_done();
        opened.list(Ok(targets));
        opened
    }

    fn list(&self, targets: Result<Vec<TargetInfo>, Localized>) {
        let capture = self.page.capture();
        let request = capture.state.borrow_mut().ask();
        capture.listed(request, targets);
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
        state.running.values().copied().flatten().collect()
    }

    fn running(&self) -> Vec<String> {
        let state = self.page.capture().state.borrow();
        let mut keys: Vec<String> = state.running.keys().cloned().collect();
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
fn a_window_that_is_gone_is_not_chosen_and_the_page_says_why() {
    let app = TestApp::with_engine("capture-choose");
    let opened = Opened::on_capture(&app, desktop(2));
    opened.capture_shown().invoke_choose("window:2:app1".into());
    opened.work_done();
    assert_eq!(app.core.config().capture, CaptureTarget::PrimaryMonitor);
    assert!(!opened.windows()[1].selected);
    let why = "Cible de capture introuvable : aucune fenêtre de app1.exe n'est ouverte.";
    assert_eq!(opened.capture_shown().get_error(), why);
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
fn a_change_waits_for_apply_while_the_replay_runs() {
    let app = TestApp::with_engine("capture-armed");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let shown = opened.capture_shown();
    let before = app.core.config().video.capture_cursor;
    let cursors = || (shown.get_cursor(), app.core.config().video.capture_cursor);
    assert!(
        shown
            .get_monitors()
            .row_data(0)
            .is_some_and(|card| card.capturing)
    );
    opened.click_on(AccessibleRole::Switch, "Afficher le curseur");
    opened.work_done();
    assert_ne!(shown.get_warning(), "");
    assert_eq!(cursors(), (!before, before));
    opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
    opened.work_done();
    assert_eq!(shown.get_warning(), "");
    assert_eq!(cursors(), (before, before));
    opened.assert_focus(AccessibleRole::Button, "Écran un");
    opened.click_on(AccessibleRole::Switch, "Afficher le curseur");
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    assert_eq!(cursors(), (!before, !before));
    assert_eq!([shown.get_warning(), shown.get_error()], ["", ""]);
    opened.assert_focus(AccessibleRole::Button, "Écran un");
}

#[test]
fn the_bar_that_opens_does_not_cover_what_was_just_chosen() {
    let app = TestApp::new("capture-under-the-bar");
    let opened = Opened::on_capture(&app, desktop(6));
    opened.resize(900, 600);
    opened.believe_armed();
    let shown = opened.capture_shown();
    for chosen in ["app0", "app3"] {
        opened.click_on(AccessibleRole::Button, chosen);
        assert_ne!(shown.get_warning(), "");
        opened.assert_focus(AccessibleRole::Button, chosen);
        opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
        assert_eq!(shown.get_warning(), "");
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
    app.receive(capture_started(&[]));
    opened.page.capture().refresh();
    assert_eq!(marks(), [(false, false), (true, true)]);
}

#[test]
fn a_page_opened_during_the_replay_holds_its_first_change() {
    let app = TestApp::new("capture-already-armed");
    app.receive(state_changed(EngineState::ReplayArmed));
    let opened = Opened::on_capture(&app, desktop(1));
    let shown = opened.capture_shown();
    let before = app.core.config().video.draw_border;
    opened.click_on(AccessibleRole::Switch, "Bordure jaune de Windows");
    opened.work_done();
    assert_eq!(shown.get_border(), !before);
    assert_eq!(app.core.config().video.draw_border, before);
    assert_ne!(shown.get_warning(), "");
}

#[test]
fn what_waits_is_applied_once_the_replay_stops() {
    let app = TestApp::with_engine("capture-stopped");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    opened.receive(state_changed(EngineState::Idle));
    opened.work_done();
    assert_eq!(app.core.config().video.draw_border, wanted);
    assert_eq!(shown.get_warning(), "");
    assert_eq!(shown.get_notice(), "Réglages appliqués");
    shell.invoke_open_view(Place::Status);
    assert!(!shell.get_leave().open);
    shell.invoke_open_view(Place::Capture);
    opened.settle();
    assert_eq!(shown.get_notice(), "", "it was read before leaving");
}

#[test]
fn an_older_answer_does_not_end_the_wait_for_the_last_save() {
    let app = TestApp::with_engine("capture-leave-late");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    shell.invoke_open_view(Place::Status);
    shell.invoke_apply();
    let older = Save {
        number: 0,
        patch: Default::default(),
        after_disarming: false,
    };
    let answer = Ok(app.core.config());
    opened.page.config_saved(Owner::Capture, &older, answer);
    assert!(shell.get_leave().applying);
    assert_eq!(shell.get_view(), Place::Capture);
    opened.work_done();
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Status);
    assert_eq!(app.core.config().video.draw_border, wanted);
}

#[test]
fn leaving_with_a_waiting_change_asks_and_apply_saves_before_leaving() {
    let app = TestApp::with_engine("capture-leave");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    shell.invoke_open_view(Place::Status);
    assert!(shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Capture);
    shell.invoke_apply();
    assert!(shell.get_leave().applying);
    opened.work_done();
    assert_eq!(app.core.config().video.draw_border, wanted);
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Status);
}

#[test]
fn a_window_closed_with_a_waiting_change_saves_it_first() {
    let app = TestApp::with_engine("capture-close");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    assert!(!opened.page.may_close());
    assert!(shell.get_leave().open);
    shell.invoke_apply();
    assert!(crate::window::page().is_some(), "the save is not over");
    opened.work_done();
    assert_eq!(app.core.config().video.draw_border, wanted);
    assert!(crate::window::page().is_none());
}

#[test]
fn a_window_whose_last_change_is_refused_stays_open() {
    let app = TestApp::new("capture-close-refused");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.arm(&app);
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    shown.invoke_set_border(!shown.get_border());
    assert!(!opened.page.may_close());
    shell.invoke_apply();
    opened.work_done();
    assert!(crate::window::page().is_some());
    assert!(!shell.get_leave().open);
    assert_eq!(shown.get_error(), "Le moteur PalaClips est arrêté.");
    assert!(opened.page.may_close());
}

#[test]
fn a_change_that_cannot_be_applied_keeps_the_page_open_and_says_why() {
    let app = TestApp::new("capture-leave-refused");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.arm(&app);
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    shown.invoke_set_border(!shown.get_border());
    shell.invoke_open_view(Place::Status);
    shell.invoke_apply();
    opened.work_done();
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Capture);
    assert_eq!(shown.get_error(), "Le moteur PalaClips est arrêté.");
    assert_eq!(shown.get_warning(), "");
    shown.invoke_set_cursor(!shown.get_cursor());
    assert_eq!(shown.get_error(), "");
}

#[test]
fn leaving_without_applying_drops_the_change() {
    let app = TestApp::new("capture-leave-discard");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.arm(&app);
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let before = shown.get_border();
    shown.invoke_set_border(!before);
    shell.invoke_open_view(Place::Status);
    shell.invoke_discard();
    opened.work_done();
    assert_eq!(shell.get_view(), Place::Status);
    assert_eq!(app.core.config().video.draw_border, before);
    shell.invoke_open_view(Place::Capture);
    opened.work_done();
    assert_eq!(shown.get_border(), before);
    assert!(!shell.get_leave().open);
}

#[test]
fn six_windows_are_live_and_a_seventh_takes_the_place_of_the_oldest() {
    let app = TestApp::new("capture-live");
    let opened = Opened::on_capture(&app, desktop(8));
    assert_eq!(opened.running().len(), 8);
    let windows = opened.windows();
    assert!(!windows[5].offers_preview && windows[6].offers_preview);
    let before = opened.ids();
    assert_eq!(before.len(), 8);
    opened
        .capture_shown()
        .invoke_preview("window:7:app6".into());
    opened.work_done();
    let running = opened.running();
    assert!(running.contains(&"window:7:app6".to_owned()));
    assert!(!running.contains(&"window:1:app0".to_owned()));
    let still = before.iter().filter(|id| system::is_running(**id));
    assert_eq!(still.count(), 7);
    assert!(opened.ids().into_iter().all(system::is_running));
    assert!(opened.windows()[0].offers_preview);
}

#[test]
fn a_frame_is_shown_on_its_card_and_a_preview_that_fails_says_so() {
    let app = TestApp::new("capture-frame");
    let opened = Opened::on_capture(&app, desktop(2));
    let capture = opened.page.capture();
    capture.frame("window:1:app0", SharedPixelBuffer::new(16, 9));
    capture
        .state
        .borrow_mut()
        .running
        .insert("window:2:app1".into(), None);
    capture.started("window:2:app1", Err(Localized::new("internal_error")));
    opened.settle();
    let windows = opened.windows();
    assert!(windows[0].live);
    assert!(!windows[1].live);
    assert_eq!(windows[1].placeholder, "Aperçu indisponible");
}

#[test]
fn the_previews_stop_in_the_background_and_on_another_page() {
    let app = TestApp::new("capture-background");
    let opened = Opened::on_capture(&app, desktop(2));
    let capture = opened.page.capture();
    let seen = opened.ids();
    assert_eq!(seen.len(), 4);
    crate::window::follow_rate(&opened.page, LevelRate::Background);
    assert!(opened.running().is_empty());
    opened.work_done();
    assert!(!seen.into_iter().any(system::is_running));
    capture.frame("window:1:app0", SharedPixelBuffer::new(16, 9));
    assert!(!opened.windows()[0].live, "it comes after the end");
    crate::window::follow_rate(&opened.page, LevelRate::Focused);
    opened.work_done();
    opened.list(Ok(desktop(2)));
    let seen = opened.ids();
    assert_eq!(seen.len(), 4);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.work_done();
    assert!(opened.running().is_empty());
    assert!(!seen.into_iter().any(system::is_running));
}

#[test]
fn a_preview_that_starts_once_nobody_waits_for_it_is_stopped() {
    let app = TestApp::new("capture-late-start");
    let opened = Opened::on_capture(&app, desktop(1));
    let screen = CaptureTarget::PrimaryMonitor;
    let start = || system::start_for_the_window(&app.core, &screen, Box::new(|_| {}));
    let late = start().expect("preview");
    assert!(system::is_running(late));
    opened.page.capture().started("window:9:gone", Ok(late));
    opened.work_done();
    assert!(!system::is_running(late));

    system::close_the_window_during_the_next_start();
    let left = start().expect("preview");
    assert!(!system::is_running(left));
    assert!(start().is_err(), "the window is closed");
}

#[test]
fn a_preview_without_any_picture_says_so_until_one_comes() {
    let app = TestApp::new("capture-no-frame");
    let opened = Opened::on_capture(&app, desktop(2));
    let capture = opened.page.capture();
    capture.frame("window:1:app0", SharedPixelBuffer::new(16, 9));
    opened.screen.after(2900);
    assert_eq!(opened.windows()[1].placeholder, "");
    opened.screen.after(200);
    opened.settle();
    assert!(opened.windows()[0].live);
    assert_eq!(opened.windows()[1].placeholder, "Aperçu indisponible");
    capture.frame("window:2:app1", SharedPixelBuffer::new(16, 9));
    assert!(opened.windows()[1].live);
    assert_eq!(opened.windows()[1].placeholder, "");
}

#[test]
fn the_wait_of_an_older_preview_says_nothing_of_the_new_one() {
    let app = TestApp::new("capture-older-wait");
    let opened = Opened::on_capture(&app, desktop(1));
    let capture = opened.page.capture();
    opened.screen.after(2000);
    capture.set_focused(false);
    capture.set_focused(true);
    opened.work_done();
    opened.list(Ok(desktop(1)));
    opened.screen.after(1500);
    opened.settle();
    assert_eq!(opened.windows()[0].placeholder, "");
    opened.screen.after(1600);
    opened.settle();
    assert_eq!(opened.windows()[0].placeholder, "Aperçu indisponible");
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

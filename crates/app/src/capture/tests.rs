use palaclips_app_core::AppEvent;
use palaclips_app_core::testing::TestApp;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::events::EngineEvent;
use slint::platform::Key;
use slint::private_unstable_api::re_exports::{AccessibleRole, AccessibleStringProperty};
use slint::{Model, SharedPixelBuffer};

use super::*;
use crate::testing::{Opened, ask_focus, has_focus, label};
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

    fn running(&self) -> Vec<String> {
        let state = self.page.capture().state.borrow();
        let mut keys: Vec<String> = state.running.keys().cloned().collect();
        keys.sort();
        keys
    }

    fn arm(&self, app: &TestApp) {
        app.receive(Self::armed());
        self.believe_armed();
    }

    // The engine stays off: what the page saves is not refused by a restart.
    fn believe_armed(&self) {
        self.page.receive(AppEvent::Engine(Self::armed()));
        self.settle();
    }

    fn armed() -> EngineEvent {
        EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        }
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
fn a_list_that_cannot_be_read_says_why_and_shows_no_card() {
    let app = TestApp::new("capture-list-error");
    let opened = Opened::at(&app, Place::Capture);
    opened.work_done();
    opened.list(Err(Localized::new("internal_error")));
    assert_ne!(opened.capture_shown().get_list_error(), "");
}

#[test]
fn a_window_that_is_gone_is_not_chosen_and_the_page_says_why() {
    let app = TestApp::new("capture-choose");
    let opened = Opened::on_capture(&app, desktop(2));
    opened.capture_shown().invoke_choose("window:2:app1".into());
    opened.work_done();
    assert_eq!(app.core.config().capture, CaptureTarget::PrimaryMonitor);
    assert!(!opened.windows()[1].selected);
    assert_ne!(opened.capture_shown().get_error(), "");
}

#[test]
fn a_change_waits_for_apply_while_the_replay_runs() {
    let app = TestApp::new("capture-armed");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.arm(&app);
    let shown = opened.capture_shown();
    assert!(
        shown
            .get_monitors()
            .row_data(0)
            .is_some_and(|card| card.capturing)
    );
    shown.invoke_set_cursor(!shown.get_cursor());
    opened.work_done();
    assert_ne!(shown.get_warning(), "");
    assert_eq!(app.core.config().video.capture_cursor, !shown.get_cursor());
    shown.invoke_discard();
    opened.work_done();
    assert_eq!(shown.get_warning(), "");
    assert_eq!(app.core.config().video.capture_cursor, shown.get_cursor());
    shown.invoke_set_cursor(!shown.get_cursor());
    shown.invoke_apply();
    opened.work_done();
    assert_eq!(shown.get_warning(), "");
    assert_eq!(app.core.config().video.capture_cursor, shown.get_cursor());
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
    assert_ne!(shown.get_error(), "");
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
    opened
        .capture_shown()
        .invoke_preview("window:7:app6".into());
    opened.work_done();
    let running = opened.running();
    assert!(running.contains(&"window:7:app6".to_owned()));
    assert!(!running.contains(&"window:1:app0".to_owned()));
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
    assert_eq!(opened.running().len(), 4);
    capture.set_focused(false);
    assert!(opened.running().is_empty());
    capture.set_focused(true);
    opened.work_done();
    opened.list(Ok(desktop(2)));
    assert_eq!(opened.running().len(), 4);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.work_done();
    assert!(opened.running().is_empty());
}

#[test]
fn the_arrows_go_from_a_card_to_its_neighbour_across_the_two_groups() {
    let app = TestApp::new("capture-arrows");
    let opened = Opened::on_capture(&app, desktop(4));
    let focused = |name: &str| {
        let card = opened.item(AccessibleRole::Button, name);
        assert!(has_focus(opened.window(), &card), "{}", label(&card));
    };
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

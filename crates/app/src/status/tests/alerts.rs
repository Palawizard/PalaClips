use slint::platform::Key;
use slint::private_unstable_api::re_exports::AccessibleRole;

use super::*;
use crate::testing::{is_whole, label};

const BUTTON: AccessibleRole = AccessibleRole::Button;
const LINE: AccessibleRole = AccessibleRole::ListItem;
const LONG: &str = "capture_source_rate_limited";

fn raised(app: &TestApp, codes: &[&'static str]) -> Opened {
    let opened = Opened::at(app, Place::Status);
    let started = capture_started(&TRACKS);
    for event in std::iter::once(started).chain(codes.iter().map(|code| alert(code))) {
        app.receive(event.clone());
        opened.receive(event);
    }
    opened.settle();
    opened
}

fn labels(opened: &Opened, role: AccessibleRole) -> Vec<String> {
    opened.items(role).iter().map(label).collect()
}

fn alerts_height(opened: &Opened) -> f32 {
    let line = opened.item(LINE, "Windows composes");
    line.geometry().size.height
}

#[test]
fn three_alerts_leave_the_tracks_in_view_in_the_smallest_window() {
    let app = TestApp::new("alerts-small-window");
    speak_english(&app);
    let opened = raised(&app, &["disk_almost_full", LONG, "capture_gpu_saturated"]);
    let quality = Some(estimate(720));
    opened.page.status().estimated((quality, quality));
    let recording = crate::testing::state_changed(EngineState::Recording);
    app.receive(recording.clone());
    opened.receive(recording);
    opened.resize(900, 600);
    opened.settle();
    let shown = Status::get(opened.page.ui());
    assert!(shown.get_recording().running);
    assert_eq!(shown.get_alerts().row_count(), 3);
    assert_eq!(
        opened
            .items(LINE)
            .iter()
            .filter(|line| label(line).starts_with("Windows"))
            .count(),
        1
    );
    for language in LANGUAGES {
        let chosen = app.core.update(|settings| settings.language = language);
        chosen.expect("language");
        opened.page.refresh();
        opened.settle();
        for track in ["01 ", "02 "] {
            let line = opened.item(LINE, track);
            assert!(is_whole(opened.window(), &line), "{track}{language:?}");
        }
    }
}

#[test]
fn an_alert_cut_by_the_window_opens_on_demand() {
    let app = TestApp::new("alerts-detail");
    speak_english(&app);
    let opened = raised(&app, &[LONG]);
    opened.resize(900, 600);
    opened.settle();
    let closed = alerts_height(&opened);
    opened.click_on(BUTTON, "Show details");
    opened.settle();
    assert!(alerts_height(&opened) > closed, "the whole text");
    opened.click_on(BUTTON, "Hide details");
    opened.settle();
    assert_eq!(alerts_height(&opened), closed);

    opened.resize(1900, 1000);
    opened.settle();
    let shown = labels(&opened, BUTTON);
    assert!(!shown.contains(&"Show details".into()), "nothing is cut");
}

#[test]
fn dismissing_every_alert_leads_to_the_tracks() {
    let app = TestApp::new("alerts-dismiss-all");
    speak_english(&app);
    let opened = raised(&app, &["disk_almost_full", LONG]);
    let button = opened.item(BUTTON, "Dismiss all");
    assert!(crate::testing::ask_focus(opened.window(), &button));
    opened.press(Key::Return);
    opened.settle();
    assert_eq!(Status::get(opened.page.ui()).get_alerts().row_count(), 0);
    opened.assert_focus(BUTTON, "Set up tracks");
}

#[test]
fn an_alert_left_alone_takes_the_focus_of_the_button_that_dismissed_them_all() {
    let app = TestApp::new("alerts-one-left");
    speak_english(&app);
    let opened = raised(&app, &["disk_almost_full", LONG]);
    let button = opened.item(BUTTON, "Dismiss all");
    assert!(crate::testing::ask_focus(opened.window(), &button));
    opened.settle();
    let cleared = EngineEvent::AlertCleared { code: LONG };
    app.receive(cleared.clone());
    opened.receive(cleared);
    opened.settle();
    assert!(!labels(&opened, BUTTON).contains(&"Dismiss all".into()));
    opened.assert_focus(BUTTON, "Dismiss this alert");
}

#[test]
fn an_alert_that_came_since_the_page_was_drawn_is_not_dismissed_unseen() {
    let app = TestApp::new("alerts-unseen");
    speak_english(&app);
    let opened = raised(&app, &["disk_almost_full", LONG]);
    app.receive(alert("capture_gpu_saturated"));
    opened.click_on(BUTTON, "Dismiss all");
    opened.settle();
    let left = labels(&opened, LINE);
    assert_eq!(Status::get(opened.page.ui()).get_alerts().row_count(), 1);
    assert!(
        !left.iter().any(|line| line.starts_with("Windows")),
        "{left:?}"
    );
}

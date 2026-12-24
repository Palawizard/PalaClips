use super::*;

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
    opened.show_a_picture(&opened.asked("window:1:app0"));
    let refused = opened.asked("window:2:app1");
    capture.started(refused, Err(Localized::new("internal_error")));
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
    let seen = opened.ids();
    assert_eq!(seen.len(), 4);
    let left = opened.asked("window:1:app0");
    crate::window::follow_rate(&opened.page, LevelRate::Background);
    assert!(opened.running().is_empty());
    opened.work_done();
    assert!(!seen.into_iter().any(system::is_running));
    opened.show_a_picture(&left);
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
fn the_screens_of_the_first_launch_stay_live_until_the_window_is_minimized() {
    let app = TestApp::new("capture-first-launch");
    let opened = Opened::on_capture(&app, desktop(2));
    let capture = opened.page.capture();
    capture.show_the_screens();
    opened.list(Ok(desktop(2)));
    assert_eq!(opened.running().len(), 2);
    crate::window::follow_rate(&opened.page, LevelRate::Background);
    opened.work_done();
    assert_eq!(opened.running().len(), 2);
    crate::window::follow_rate(&opened.page, LevelRate::Off);
    opened.work_done();
    assert!(opened.running().is_empty());
}

#[test]
fn a_preview_that_starts_once_nobody_waits_for_it_is_stopped() {
    let app = TestApp::new("capture-late-start");
    let opened = Opened::on_capture(&app, desktop(1));
    let screen = CaptureTarget::PrimaryMonitor;
    let start = || system::start_for_the_window(&app.core, &screen, Box::new(|_| {}));
    let late = start().expect("preview");
    assert!(system::is_running(late));
    let gone = Asked {
        key: "window:9:gone".into(),
        number: 1,
    };
    opened.page.capture().started(gone, Ok(late));
    opened.work_done();
    assert!(!system::is_running(late));

    system::close_the_window_during_the_next_start();
    let left = start().expect("preview");
    assert!(!system::is_running(left));
    assert!(start().is_err(), "the window is closed");
}

#[test]
fn a_card_left_then_seen_again_while_its_preview_starts_has_only_one() {
    let app = TestApp::new("capture-hasty");
    let opened = Opened::on_capture(&app, desktop(8));
    let capture = opened.page.capture();
    capture.set_rate(LevelRate::Background);
    for rate in [
        LevelRate::Focused,
        LevelRate::Background,
        LevelRate::Focused,
    ] {
        capture.set_rate(rate);
    }
    opened.work_done();
    opened.list(Ok(desktop(8)));
    let running = opened.ids();
    assert_eq!(running.len(), 8);
    assert!(running.into_iter().all(system::is_running));
    assert_eq!(opened.previews_that_run(), 8);
    let cards = opened.windows();
    assert!(cards.iter().all(|card| card.placeholder.is_empty()));
}

#[test]
fn a_preview_left_while_it_starts_shows_nothing_and_its_refusal_is_not_told() {
    let app = TestApp::new("capture-left-starting");
    let opened = Opened::on_capture(&app, desktop(1));
    let capture = opened.page.capture();
    let left = || {
        capture.set_rate(LevelRate::Focused);
        capture.set_rate(LevelRate::Background);
    };
    capture.set_rate(LevelRate::Background);
    left();
    let asked = opened.asked("window:1:app0");
    opened.show_a_picture(&asked);
    assert!(!opened.windows()[0].live);
    capture.started(asked, Err(Localized::new("internal_error")));
    assert_eq!(opened.windows()[0].placeholder, "");
    opened.work_done();
    assert!(opened.running().is_empty());
    assert_eq!(opened.previews_that_run(), 0);
}

#[test]
fn a_preview_without_any_picture_says_so_until_one_comes() {
    let app = TestApp::new("capture-no-frame");
    let opened = Opened::on_capture(&app, desktop(2));
    opened.show_a_picture(&opened.asked("window:1:app0"));
    opened.screen.pass(2900);
    assert_eq!(opened.windows()[1].placeholder, "");
    opened.screen.pass(200);
    opened.settle();
    assert!(opened.windows()[0].live);
    assert_eq!(opened.windows()[1].placeholder, "Aperçu indisponible");
    opened.show_a_picture(&opened.asked("window:2:app1"));
    assert!(opened.windows()[1].live);
    assert_eq!(opened.windows()[1].placeholder, "");
}

#[test]
fn the_wait_of_an_older_preview_says_nothing_of_the_new_one() {
    let app = TestApp::new("capture-older-wait");
    let opened = Opened::on_capture(&app, desktop(1));
    let capture = opened.page.capture();
    opened.screen.pass(2000);
    capture.set_rate(LevelRate::Background);
    capture.set_rate(LevelRate::Focused);
    opened.work_done();
    opened.list(Ok(desktop(1)));
    opened.screen.pass(1500);
    opened.settle();
    assert_eq!(opened.windows()[0].placeholder, "");
    opened.screen.pass(1600);
    opened.settle();
    assert_eq!(opened.windows()[0].placeholder, "Aperçu indisponible");
}

#[test]
fn a_preview_that_does_not_start_again_does_not_pass_off_its_old_picture_as_live() {
    let app = TestApp::new("capture-frozen");
    let opened = Opened::on_capture(&app, desktop(2));
    let capture = opened.page.capture();
    opened.show_a_picture(&opened.asked("window:1:app0"));
    opened.show_a_picture(&opened.asked("window:2:app1"));
    capture.set_rate(LevelRate::Background);
    capture.set_rate(LevelRate::Focused);
    opened.work_done();
    opened.list(Ok(desktop(2)));
    assert!(
        opened.windows()[0].live,
        "the old one stays during the wait"
    );
    opened.show_a_picture(&opened.asked("window:2:app1"));
    opened.screen.pass(3100);
    opened.settle();
    let cards = opened.windows();
    assert!(!cards[0].live && cards[1].live);
    assert_eq!(cards[0].placeholder, "Aperçu indisponible");
    opened.show_a_picture(&opened.asked("window:1:app0"));
    assert!(opened.windows()[0].live);
}

#[test]
fn a_preview_refused_when_the_window_comes_back_leaves_no_old_picture() {
    let app = TestApp::new("capture-refused-again");
    let opened = Opened::on_capture(&app, desktop(1));
    let capture = opened.page.capture();
    opened.show_a_picture(&opened.asked("window:1:app0"));
    let refused = opened.asked("window:1:app0");
    capture.started(refused, Err(Localized::new("internal_error")));
    assert!(!opened.windows()[0].live);
}

#[test]
fn a_window_closed_during_its_preview_leaves_no_picture_and_the_list_is_read_again() {
    let app = TestApp::new("capture-closed-window");
    let opened = Opened::on_capture(&app, desktop(2));
    let closed = opened.asked("window:1:app0");
    opened.show_a_picture(&closed);
    let request = opened.page.capture().state.borrow().request;
    let running = opened.ids().len();
    opened.page.capture().previewed(&closed, Shown::Closed);
    let card = &opened.windows()[0];
    assert!(!card.live);
    assert_eq!(card.placeholder, "Aperçu indisponible");
    assert_eq!(opened.page.capture().state.borrow().request, request + 1);
    assert_eq!(opened.ids().len(), running - 1);
    opened.show_a_picture(&closed);
    assert!(!opened.windows()[0].live, "a picture that was on its way");
    opened.work_done();
    assert_eq!(opened.previews_that_run(), opened.ids().len());
}

#[test]
fn a_picture_that_cannot_be_read_any_more_leaves_its_card_until_the_next_one() {
    let app = TestApp::new("capture-unreadable");
    let opened = Opened::on_capture(&app, desktop(1));
    let asked = opened.asked("window:1:app0");
    opened.show_a_picture(&asked);
    opened.page.capture().previewed(&asked, Shown::Unreadable);
    assert!(!opened.windows()[0].live);
    assert_eq!(opened.windows()[0].placeholder, "Aperçu indisponible");
    opened.show_a_picture(&asked);
    assert!(opened.windows()[0].live);
}

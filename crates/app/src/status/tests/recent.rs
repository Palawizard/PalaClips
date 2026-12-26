use palaclips_app_core::notice::Opens;
use palaclips_app_core::testing::delete_once_free;
use slint::platform::Key;
use slint::private_unstable_api::re_exports::AccessibleRole;

use super::*;
use crate::drag::DRAGGED;
use crate::ui::{Menus, Shell};

const CARD: AccessibleRole = AccessibleRole::ListItem;

fn with_a_clip(app: &TestApp) -> Opened {
    app.clip("a");
    shown(app)
}

fn shown(app: &TestApp) -> Opened {
    app.open_library();
    let opened = Opened::at(app, Place::Status);
    opened.page.status().load_library();
    opened.work_done();
    opened.settle();
    opened
}

fn open_the_menu(opened: &Opened) {
    let card = opened.item(CARD, "app-core-a");
    assert!(crate::testing::ask_focus(opened.window(), &card));
    opened.press(Key::Menu);
}

#[test]
fn the_menu_of_a_recent_clip_copies_its_file() {
    let app = TestApp::new("recent-copy");
    speak_english(&app);
    let opened = with_a_clip(&app);
    open_the_menu(&opened);
    let rows = Menus::get(opened.page.ui()).get_rows();
    let rows: Vec<String> = rows.iter().map(|row| row.text.into()).collect();
    assert_eq!(rows.len(), 4);
    opened.press(Key::DownArrow);
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(app.shell.copied().len(), 1);
    let notice = Status::get(opened.page.ui()).get_notice();
    assert!(notice.starts_with("File copied"), "{notice}");
    opened.assert_focus(CARD, "app-core-a");

    opened.hold(&[Key::Control], "c");
    opened.work_done();
    assert_eq!(app.shell.copied().len(), 2, "with the keys too");
}

#[test]
fn a_right_click_on_a_recent_clip_opens_it_in_the_player() {
    let app = TestApp::new("recent-open");
    speak_english(&app);
    let opened = with_a_clip(&app);
    let card = opened.item(CARD, "app-core-a");
    opened.click(inside(&card, 0.5, 0.5), PointerEventButton::Right);
    opened.click_on(CARD, "Open");
    opened.work_done();
    assert!(opened.page.player().is_open());
}

#[test]
fn a_recent_clip_is_dragged_out_of_the_window_without_opening() {
    let app = TestApp::new("recent-drag");
    let file = app.clip("a");
    let opened = shown(&app);
    let place = inside(&opened.item(CARD, "app-core-a"), 0.5, 0.5);
    opened.drag(place, (place.0 + 5.0, place.1));
    opened.work_done();
    assert!(DRAGGED.take().is_empty(), "a hand that shakes");
    opened.drag(place, (place.0 + 30.0, place.1));
    opened.work_done();
    assert_eq!(DRAGGED.take(), [vec![file.clone()]]);
    assert!(!opened.page.player().is_open());

    delete_once_free(file);
    opened.drag(place, (place.0 + 30.0, place.1));
    opened.work_done();
    assert!(DRAGGED.take().is_empty(), "it has left the disk");
    assert_ne!(Status::get(opened.page.ui()).get_notice(), "");
}

#[test]
fn the_menu_of_a_recent_clip_compresses_it_and_the_link_shows_them_all() {
    let app = TestApp::new("recent-compress");
    speak_english(&app);
    let opened = with_a_clip(&app);
    let place = || Shell::get(opened.page.ui()).get_view();
    opened.click_on(AccessibleRole::Button, "See all");
    assert_eq!(place(), Place::Gallery);
    opened.page.show_noticed(&Opens::Status);
    opened.settle();
    open_the_menu(&opened);
    opened.press(Key::DownArrow);
    opened.press(Key::DownArrow);
    opened.press(Key::Return);
    opened.settle();
    assert_eq!(place(), Place::Compress);
}

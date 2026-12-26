use std::path::PathBuf;

use palaclips_engine::library::ClipQuery;

use super::*;

const UNDO_MS: u64 = 6000;

pub(super) fn on_disk(app: &TestApp, names: &[&str]) -> Vec<Clip> {
    for name in names {
        app.clip(name);
    }
    app.open_library();
    let listing = app.core.clip_listing(&ClipQuery::default());
    listing.expect("listing").clips
}

impl Opened {
    pub(super) fn paths(&self) -> Vec<PathBuf> {
        let cards = self.cards().into_iter();
        cards.map(|card| card.path.as_str().into()).collect()
    }
}

fn left(app: &TestApp) -> Vec<PathBuf> {
    let clips = app.core.list_clips(&ClipQuery::default()).expect("clips");
    clips.into_iter().map(|clip| clip.path.into()).collect()
}

#[test]
fn a_trashed_clip_reaches_the_recycle_bin_once_the_time_to_undo_is_over() {
    let app = TestApp::new("gallery-recycle-due");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b", "c"]));
    let shown = opened.paths();
    opened.focus_first();
    opened.press(Key::Delete);
    opened.screen.pass(UNDO_MS - 500);
    opened.work_done();
    assert_eq!(app.shell.recycled(), Vec::<PathBuf>::new());
    assert!(shown[0].exists());
    assert_eq!(left(&app).len(), 3);
    opened.screen.pass(1000);
    opened.work_done();
    assert_eq!(app.shell.recycled(), [shown[0].clone()]);
    let left = left(&app);
    assert_eq!(left.len(), 2);
    assert!(!left.contains(&shown[0]), "gone from the library");
    assert!(app.shell.toasts().is_empty());
}

#[test]
fn a_clip_taken_back_never_reaches_the_recycle_bin() {
    let app = TestApp::new("gallery-recycle-undone");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b"]));
    opened.focus_first();
    opened.press(Key::Delete);
    opened.shown().invoke_undo();
    opened.screen.pass(UNDO_MS + 1000);
    opened.work_done();
    assert_eq!(app.shell.recycled(), Vec::<PathBuf>::new());
    assert_eq!(left(&app).len(), 2);
}

#[test]
fn a_second_delete_sends_the_first_clips_without_waiting() {
    let app = TestApp::new("gallery-recycle-twice");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b", "c"]));
    let shown = opened.paths();
    opened.focus_first();
    opened.press(Key::Delete);
    opened.press(Key::Delete);
    opened.work_done();
    assert_eq!(app.shell.recycled(), [shown[0].clone()]);
    assert_eq!(opened.paths(), [shown[2].clone()]);
    opened.screen.pass(UNDO_MS + 1000);
    opened.work_done();
    assert_eq!(app.shell.recycled(), shown[..2]);
    assert_eq!(left(&app), [shown[2].clone()]);
}

#[test]
fn the_clips_that_wait_reach_the_recycle_bin_when_the_page_is_left() {
    let app = TestApp::new("gallery-recycle-left");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b", "c"]));
    let shown = opened.paths();
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::RightArrow);
    opened.press(Key::Delete);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.work_done();
    assert_eq!(app.shell.recycled(), shown[..2]);
    assert_eq!(left(&app), [shown[2].clone()]);
}

#[test]
fn the_clips_that_wait_reach_the_recycle_bin_when_the_window_closes() {
    let app = TestApp::new("gallery-recycle-closed");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b"]));
    let shown = opened.paths();
    opened.focus_first();
    opened.press(Key::Delete);
    opened.gallery().close();
    assert_eq!(app.shell.recycled(), [shown[0].clone()]);
    assert_eq!(left(&app), [shown[1].clone()]);
    assert!(app.shell.toasts().is_empty());
}

// Two clips thrown away on a drive that has no recycle bin.
fn refused(app: &TestApp) -> (Opened, Vec<PathBuf>) {
    app.shell.refuse_recycle();
    let opened = Opened::with(app, on_disk(app, &["a", "b", "c"]));
    let shown = opened.paths();
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::RightArrow);
    opened.press(Key::Delete);
    opened.screen.pass(UNDO_MS + 1000);
    opened.work_done();
    opened.work_done();
    (opened, shown)
}

#[test]
fn clips_without_a_recycle_bin_come_back_while_the_question_is_open() {
    let app = TestApp::new("gallery-no-bin-kept");
    let (opened, shown) = refused(&app);
    assert!(opened.shown().get_deletion_asked());
    assert_eq!(
        opened.shown().get_deletion_title(),
        "Supprimer définitivement 2 clips ?"
    );
    assert_eq!(opened.shown().get_error(), "", "the question says it");
    assert_eq!(opened.paths(), shown);
    opened.assert_focus(AccessibleRole::Button, "Annuler");
    opened.press(Key::Return);
    opened.work_done();
    assert!(!opened.shown().get_deletion_asked());
    assert!(shown.iter().all(|clip| clip.exists()));
    assert_eq!(left(&app).len(), 3);
}

#[test]
fn clips_without_a_recycle_bin_are_deleted_once_it_is_confirmed() {
    let app = TestApp::new("gallery-no-bin-deleted");
    let (opened, shown) = refused(&app);
    opened.press(Key::Tab);
    opened.assert_focus(AccessibleRole::Button, "Supprimer");
    opened.press(Key::Return);
    opened.work_done();
    opened.work_done();
    assert_eq!(left(&app), [shown[2].clone()]);
    assert_eq!(opened.paths(), [shown[2].clone()]);
    assert!(!shown[0].exists() && !shown[1].exists());
    let title = opened.cards()[0].description.to_string();
    opened.assert_card_focus(&title);
}

#[test]
fn a_clip_open_elsewhere_is_named_and_stays_on_the_page() {
    let app = TestApp::new("gallery-no-bin-held");
    let (opened, shown) = refused(&app);
    let held = palaclips_app_core::testing::hold(&shown[0]);
    opened.press(Key::Tab);
    opened.press(Key::Return);
    opened.work_done();
    opened.work_done();
    drop(held);
    let name = shown[0].file_name().and_then(|name| name.to_str());
    let error = opened.shown().get_error();
    assert!(error.starts_with(name.expect("name")), "{error}");
    assert_eq!(opened.paths(), [shown[0].clone(), shown[2].clone()]);
}

#[test]
fn escape_keeps_the_clips_without_a_recycle_bin() {
    let app = TestApp::new("gallery-no-bin-escape");
    let (opened, shown) = refused(&app);
    opened.press(Key::Escape);
    opened.work_done();
    assert!(!opened.shown().get_deletion_asked());
    assert!(shown.iter().all(|clip| clip.exists()));
}

#[test]
fn a_clip_without_a_recycle_bin_stays_when_the_window_closes() {
    let app = TestApp::new("gallery-no-bin-closed");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b"]));
    let shown = opened.paths();
    app.shell.refuse_recycle();
    opened.focus_first();
    opened.press(Key::Delete);
    opened.gallery().close();
    assert!(shown[0].exists());
    assert_eq!(left(&app).len(), 2);
    assert_eq!(app.shell.toasts().len(), 1, "it is said without the window");
}

#[test]
fn a_question_left_with_the_window_says_that_the_clips_are_kept() {
    let app = TestApp::new("gallery-no-bin-unanswered");
    let (opened, shown) = refused(&app);
    assert!(app.shell.toasts().is_empty());
    opened.gallery().close();
    assert!(shown.iter().all(|clip| clip.exists()));
    assert_eq!(app.shell.toasts().len(), 1);
}

#[test]
fn a_clip_without_a_recycle_bin_is_asked_about_on_the_page_that_follows() {
    let app = TestApp::new("gallery-no-bin-left");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b"]));
    let shown = opened.paths();
    app.shell.refuse_recycle();
    opened.focus_first();
    opened.press(Key::Delete);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.work_done();
    assert!(opened.shown().get_deletion_asked());
    assert!(shown.iter().all(|clip| clip.exists()));
}

#[test]
fn a_clip_that_windows_took_away_leaves_the_page_and_is_named() {
    let app = TestApp::new("gallery-recycle-lost");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b"]));
    let shown = opened.paths();
    app.shell.lose_when_recycled();
    opened.focus_first();
    opened.press(Key::Delete);
    opened.screen.pass(UNDO_MS + 1000);
    opened.work_done();
    opened.work_done();
    assert_eq!(opened.paths(), shown[1..]);
    assert_eq!(left(&app), shown[1..]);
    let name = shown[0]
        .file_name()
        .and_then(|name| name.to_str())
        .expect("name");
    let error = opened.shown().get_error();
    assert!(error.contains(name), "{error}");
}

#[test]
fn an_error_hidden_by_the_undo_is_kept_when_the_page_is_left() {
    let app = TestApp::new("gallery-error-unread");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b", "c"]));
    let kept = || {
        let alerts = app.core.status().expect("status").alerts.into_iter();
        alerts.map(|alert| alert.text.code).collect::<Vec<_>>()
    };
    opened.focus_first();
    opened.press(Key::Delete);
    opened.gallery().tell(Localized::new("disk_full"));
    opened.settle();
    assert_eq!(opened.shown().get_error(), "", "the undo hides it");
    opened.press("f");
    opened.work_done();
    assert_eq!(kept(), Vec::<&str>::new());
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.work_done();
    assert_eq!(kept(), ["disk_full"]);
}

#[test]
fn the_next_card_takes_the_focus_of_a_single_trashed_clip() {
    let app = TestApp::new("gallery-recycle-focus");
    let opened = Opened::with(&app, clips(0..4));
    opened.focus_first();
    opened.press(Key::Delete);
    opened.assert_card_focus("clip 1,");
    opened.press(Key::RightArrow);
    opened.press(Key::Delete);
    opened.assert_card_focus("clip 3,");
    assert_eq!(opened.titles(), ["clip 1", "clip 3"]);
}

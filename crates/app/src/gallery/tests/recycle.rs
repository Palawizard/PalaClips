use std::path::PathBuf;

use palaclips_engine::library::ClipQuery;

use super::*;

const UNDO_MS: u64 = 6000;

pub(super) fn on_disk(app: &TestApp, names: &[&str]) -> Vec<Clip> {
    for name in names {
        app.clip(name);
    }
    app.open_library();
    let listing = read_listing(&app.core, &ClipQuery::default());
    listing.expect("listing").clips
}

impl Opened {
    pub(super) fn work_done(&self) {
        self.settle();
        assert!(self.page.worker().wait(Duration::from_secs(20)));
    }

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
    opened.screen.after(UNDO_MS - 500);
    opened.work_done();
    assert_eq!(app.shell.recycled(), Vec::<PathBuf>::new());
    assert!(shown[0].exists());
    assert_eq!(left(&app).len(), 3);
    opened.screen.after(1000);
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
    opened.screen.after(UNDO_MS + 1000);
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
    opened.screen.after(UNDO_MS + 1000);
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

#[test]
fn the_next_card_takes_the_focus_of_a_single_trashed_clip() {
    let app = TestApp::new("gallery-recycle-focus");
    let opened = Opened::with(&app, clips(0..4));
    opened.focus_first();
    opened.press(Key::Delete);
    opened.assert_focus("clip 1,");
    opened.press(Key::RightArrow);
    opened.press(Key::Delete);
    opened.assert_focus("clip 3,");
    assert_eq!(opened.titles(), ["clip 1", "clip 3"]);
}

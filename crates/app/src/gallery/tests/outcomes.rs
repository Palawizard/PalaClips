use super::*;
use crate::gallery::actions::for_each;

#[test]
fn a_late_answer_about_a_name_leaves_the_name_being_typed() {
    let app = TestApp::new("gallery-late-name");
    let opened = Opened::with(&app, clips(0..4));
    let gallery = opened.gallery();
    opened.focus_first();
    opened.press(Key::F2);
    let other = opened.cards()[2].path.to_string();
    let typed = || {
        let state = gallery.state.borrow();
        let renaming = state.renaming.as_ref();
        renaming.is_some_and(|now| !now.sent && now.error.is_none())
    };
    gallery.name_changed(&other, Err(Localized::new("clip_name_taken")));
    assert!(typed());
    assert_ne!(opened.shown().get_error(), "", "said on the page instead");
    gallery.name_changed(&other, Ok("C:\\Clips\\x.mp4".into()));
    opened.settle();
    assert!(typed());
    assert_eq!(opened.titles()[2], "x");
}

#[test]
fn a_renamed_clip_stays_selected() {
    let app = TestApp::new("gallery-renamed-selected");
    let opened = Opened::with(&app, clips(0..3));
    opened.focus_first();
    opened.hold(&[Key::Control], " ");
    assert_eq!(opened.selected(), ["clip 0"]);
    let path = opened.cards()[0].path.to_string();
    let renamed = Ok("C:\\Clips\\x.mp4".into());
    opened.gallery().name_changed(&path, renamed);
    opened.settle();
    assert_eq!(opened.selected(), ["x"]);
}

#[test]
fn only_the_clips_not_taken_back_wait_for_the_recycle_bin() {
    let app = TestApp::new("gallery-waiting");
    let opened = Opened::with(&app, clips(0..3));
    let waiting = || opened.gallery().state.borrow_mut().trash.flush();
    opened.focus_first();
    let path = opened.cards()[0].path.to_string();
    opened.press(Key::Delete);
    opened.shown().invoke_undo();
    assert_eq!(waiting(), Vec::<String>::new());
    opened.answer(Ok(clips(0..3)));
    opened.focus_first();
    opened.press(Key::Delete);
    assert_eq!(waiting(), [path]);
}

#[test]
fn a_clip_that_fails_does_not_stop_the_ones_after_it() {
    let app = TestApp::new("gallery-for-each");
    let known = [app.clip("a"), app.clip("b")].map(|path| path.to_string_lossy().into_owned());
    app.open_library();
    let [first, last] = known.clone();
    let paths = vec![first, "C:\\Clips\\unknown.mp4".into(), last];
    let star = |core: &AppCore, path: &str| core.set_clip_favorite(path, true);
    let (done, error) = for_each(&app.core, paths, star);
    assert_eq!(done, known);
    assert_eq!(error.map(|error| error.code), Some("clip_unknown"));
}

#[test]
fn a_clip_kept_by_windows_when_the_app_closes_is_announced() {
    let app = TestApp::new("gallery-closed");
    app.open_library();
    let opened = Opened::with(&app, clips(0..2));
    opened.focus_first();
    opened.press(Key::Delete);
    opened.gallery().close();
    assert_eq!(app.shell.toasts().len(), 1);
    let alerts = app.core.status().expect("status").alerts;
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].text.code, "clip_failed");
    assert_eq!(alerts[0].text.params["reason"]["code"], "clip_unknown");
}

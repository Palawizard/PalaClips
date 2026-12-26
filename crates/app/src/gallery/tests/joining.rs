use std::path::PathBuf;
use std::time::Duration;

use palaclips_app_core::joining::{JoinFinished, JoinProgress};

use super::*;
use crate::testing::is_enabled;
use crate::ui::Join;

struct Joined {
    opened: Opened,
    app: TestApp,
    clips: [PathBuf; 2],
}

impl Joined {
    // The box asked for from the menu of two selected clips.
    fn asked(name: &str, clips: fn(&TestApp) -> [PathBuf; 2]) -> Self {
        let app = TestApp::new(name);
        let clips = clips(&app);
        app.open_library();
        let opened = Opened::at(&app, Place::Gallery);
        opened.work_done();
        assert_eq!(opened.cards().len(), 2);
        opened.focus_first();
        opened.hold(&[Key::Control], "a");
        let right = PointerEventButton::Right;
        let first = opened.cards()[0].description.to_string();
        opened.click(opened.middle(&first), right);
        opened.click_on(AccessibleRole::ListItem, "Assembler");
        opened.work_done();
        Self { opened, app, clips }
    }

    fn alike(name: &str) -> Self {
        Self::asked(name, |app| {
            ["premier", "second"].map(|name| app.video_clip(name))
        })
    }

    fn shown(&self) -> Join<'_> {
        Join::get(self.opened.page.ui())
    }

    fn rows(&self) -> Vec<String> {
        self.shown()
            .get_rows()
            .iter()
            .map(|row| row.down.into())
            .collect()
    }

    fn started(&self) {
        self.opened.click_on(AccessibleRole::Button, "Assembler");
        self.opened.work_done();
    }

    fn finished(&self) -> JoinFinished {
        let ended = |event: &AppEvent| matches!(event, AppEvent::JoinFinished(_));
        self.app.shell.wait_for(ended);
        let mut events = self.app.shell.events().into_iter();
        match events.find(ended) {
            Some(AppEvent::JoinFinished(finished)) => finished,
            other => panic!("{other:?}"),
        }
    }

    fn videos(&self) -> Vec<String> {
        let folder = self.clips[0].parent().expect("folder");
        let files = std::fs::read_dir(folder).expect("folder");
        let names = files.map(|file| file.expect("file").file_name().into_string().expect("name"));
        names.filter(|name| name.contains("_assemblage")).collect()
    }

    fn receive(&self, finished: JoinFinished) {
        self.opened.page.receive(AppEvent::JoinFinished(finished));
        self.opened.work_done();
    }

    fn failed(&self) -> JoinFinished {
        let path = |clip: &PathBuf| clip.to_string_lossy().into_owned();
        JoinFinished {
            path: None,
            sources: self.clips.iter().map(path).collect(),
            error: Some(Localized::new("disk_full")),
            ..self.finished()
        }
    }
}

#[test]
fn joined_clips_end_as_a_new_clip_that_has_the_focus() {
    let test = Joined::alike("gallery-join-done");
    let opened = &test.opened;
    assert!(test.shown().get_open() && test.shown().get_ready());
    opened.assert_focus(AccessibleRole::Button, "Assembler");
    test.started();
    assert!(test.shown().get_running());
    test.receive(test.finished());
    assert!(!test.shown().get_open());
    assert_eq!(opened.cards().len(), 3);
    assert!(opened.shown().get_notice().contains("_assemblage"));
    let focused = opened.shown().get_focused_path();
    assert!(focused.contains("_assemblage"), "{focused}");
    let cards = opened.items(AccessibleRole::ListItem);
    assert!(cards.iter().any(|card| has_focus(opened.window(), card)));
    assert!(test.clips.iter().all(|clip| clip.exists()));
}

#[test]
fn the_order_is_changed_with_the_keyboard_and_the_focus_follows_the_clip() {
    let test = Joined::alike("gallery-join-order");
    let opened = &test.opened;
    let before = test.rows();
    opened.press(Key::Tab);
    opened.assert_focus(AccessibleRole::Button, &before[0]);
    opened.press(Key::Return);
    let after = test.rows();
    assert_eq!(after, [before[1].clone(), before[0].clone()]);
    opened.assert_focus(
        AccessibleRole::Button,
        &before[0].replace("Descendre", "Monter"),
    );
    for _ in 0..8 {
        opened.press(Key::Tab);
        let buttons = opened.items(AccessibleRole::Button);
        let inside_the_box = buttons.iter().any(|item| has_focus(opened.window(), item));
        assert!(inside_the_box, "the focus left the box");
    }
}

#[test]
fn clips_that_do_not_go_together_are_refused_with_the_reason() {
    let test = Joined::asked("gallery-join-refused", |app| {
        [app.video_clip("muet"), app.video_clip_with_sound("son")]
    });
    let shown = test.shown();
    assert_ne!(shown.get_trouble(), "");
    let start = test.opened.item(AccessibleRole::Button, "Assembler");
    assert!(!is_enabled(&start));
    test.opened.press(Key::Escape);
    test.opened.settle();
    assert!(!shown.get_open());
    let cards = test.opened.items(AccessibleRole::ListItem);
    let focused = |card| has_focus(test.opened.window(), card);
    assert!(
        cards.iter().any(focused),
        "the focus comes back to the clips"
    );
}

#[test]
fn the_box_shows_the_progress_then_says_why_it_failed() {
    let test = Joined::alike("gallery-join-failed");
    let shown = test.shown();
    test.started();
    let failed = test.failed();
    let progress = JoinProgress {
        id: failed.id,
        progress: 0.5,
    };
    test.opened.page.receive(AppEvent::JoinProgress(progress));
    test.opened.settle();
    assert!((shown.get_done() - 0.5).abs() < 1e-6);
    test.receive(failed);
    assert!(shown.get_open() && shown.get_ready());
    assert_ne!(shown.get_trouble(), "");
    assert_eq!(test.opened.shown().get_error(), "", "said once");
}

#[test]
fn a_failure_is_said_on_the_page_once_the_box_is_closed() {
    let test = Joined::alike("gallery-join-left");
    test.started();
    let failed = test.failed();
    test.opened.page.gallery().hide();
    assert!(!test.shown().get_open());
    test.opened.page.gallery().show();
    test.receive(failed);
    assert_ne!(test.opened.shown().get_error(), "");
}

#[test]
fn giving_up_before_the_video_has_started_writes_nothing() {
    let test = Joined::alike("gallery-join-given-up");
    let (release, held) = std::sync::mpsc::channel::<()>();
    let busy = move |_: &AppCore| held.recv_timeout(Duration::from_secs(20)).ok();
    test.opened.gallery().worker.run(busy, |_| {});
    test.opened.click_on(AccessibleRole::Button, "Assembler");
    test.opened.press(Key::Escape);
    release.send(()).expect("release");
    test.opened.work_done();
    assert!(!test.shown().get_open());
    let running = || test.app.core.quit_question().is_some();
    palaclips_app_core::testing::wait_until(|| !running());
    assert_eq!(test.videos(), Vec::<String>::new());
    assert_eq!(test.opened.shown().get_error(), "");
}

#[test]
fn giving_up_a_video_half_written_stops_it_and_leaves_no_file() {
    let test = Joined::alike("gallery-join-stopped");
    let held = test.app.shell.hold_a_join();
    test.started();
    let moved = |event: &AppEvent| matches!(event, AppEvent::JoinProgress(_));
    test.app.shell.wait_for(moved);
    test.opened.press(Key::Escape);
    held.send(()).expect("held");
    let finished = test.finished();
    assert_eq!(finished.error.expect("given up").code, "export_cancelled");
    assert_eq!(test.videos(), Vec::<String>::new());
}

#[test]
fn the_bar_joins_the_selected_clips_in_the_order_of_the_box() {
    let app = TestApp::new("gallery-join-bar");
    let clips = ["premier", "second"].map(|name| app.video_clip(name));
    app.open_library();
    let opened = Opened::at(&app, Place::Gallery);
    opened.work_done();
    opened.focus_first();
    opened.hold(&[Key::Control], "a");
    opened.click_on(AccessibleRole::Button, "Assembler");
    opened.work_done();
    let test = Joined { opened, app, clips };
    assert!(test.shown().get_open());
    let titles = || {
        let rows = test.shown().get_rows();
        rows.iter()
            .map(|row| row.title.to_string())
            .collect::<Vec<_>>()
    };
    let before = titles();
    test.opened.press(Key::Tab);
    test.opened.press(Key::Return);
    let asked = titles();
    assert_eq!(asked, [before[1].clone(), before[0].clone()]);
    test.shown().invoke_start();
    test.opened.work_done();
    let sources = test.finished().sources;
    for (source, title) in sources.iter().zip(&asked) {
        assert!(source.contains(title), "{sources:?} for {asked:?}");
    }
}

#[test]
fn a_join_refused_once_its_box_is_closed_is_said_on_the_page() {
    let test = Joined::alike("gallery-join-refused-late");
    std::fs::remove_file(&test.clips[1]).expect("removed");
    test.app.open_library();
    test.opened.click_on(AccessibleRole::Button, "Assembler");
    test.opened.page.gallery().hide();
    test.opened.page.gallery().show();
    test.opened.work_done();
    let error = test.opened.shown().get_error();
    assert!(error.contains("econd.mp4"), "{error}");
}

#[test]
fn a_join_that_ends_behind_another_page_is_notified_once() {
    let test = Joined::alike("gallery-join-elsewhere");
    test.started();
    let finished = test.finished();
    test.app
        .shell
        .wait_for(|event| matches!(event, AppEvent::JoinFinished(_)));
    let before = test.app.shell.toasts().len();
    test.receive(finished.clone());
    assert_eq!(test.app.shell.toasts().len(), before, "the page says it");
    Shell::get(test.opened.page.ui()).invoke_open_view(Place::Status);
    test.receive(finished);
    assert_eq!(test.app.shell.toasts().len(), before + 1);
}

#[test]
fn giving_up_closes_the_box_without_a_message() {
    let test = Joined::alike("gallery-join-cancelled");
    test.started();
    let id = test.finished().id;
    test.opened.press(Key::Escape);
    test.opened.settle();
    assert!(!test.shown().get_open());
    test.receive(JoinFinished {
        id,
        sources: Vec::new(),
        path: None,
        error: Some(Localized::new("export_cancelled")),
    });
    assert_eq!(test.opened.shown().get_error(), "");
    assert_eq!(test.opened.shown().get_notice(), "");
}

#[test]
fn the_question_about_quitting_comes_first_and_gives_the_box_back() {
    let test = Joined::alike("gallery-join-quit");
    let opened = &test.opened;
    test.started();
    test.app.running_export(900);
    let question = test.app.core.quit_question().expect("question");
    opened.page.ask_to_quit(question);
    opened.settle();
    assert!(opened.items(AccessibleRole::Button).iter().all(|item| {
        let name = label(item);
        !name.starts_with("Monter") && !name.starts_with("Descendre")
    }));
    Shell::get(opened.page.ui()).invoke_stay_open();
    opened.settle();
    assert!(test.shown().get_open());
    opened.assert_focus(AccessibleRole::Button, "Annuler");
}

#[test]
fn every_language_fits_in_the_box() {
    let test = Joined::alike("gallery-join-languages");
    test.opened.resize(900, 600);
    test.opened.assert_every_language_fits(&test.app);
    test.started();
    test.opened.assert_every_language_fits(&test.app);
}

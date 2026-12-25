use std::path::{Path, PathBuf};

use super::*;

// The window lets go of the app before the app ends.
struct Exported {
    opened: OnScreen,
    app: TestApp,
    clip: PathBuf,
}

impl Exported {
    fn new(name: &str) -> Self {
        let app = TestApp::new(name);
        let clip = app.video_clip("clip");
        app.open_library();
        let opened = OnScreen::at(&app, Place::Gallery);
        let found = ClipToPlay::read(&app.core, &clip.to_string_lossy(), false);
        opened.page.clip_found(found);
        opened.settle();
        Self { opened, app, clip }
    }

    fn export(&self) {
        self.app.shell.clear();
        self.opened.player_shown().invoke_export();
        self.opened.work_done();
        let ended = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
        self.app.shell.wait_for(ended);
        let events = self.app.shell.events();
        let ended = events.into_iter().find(ended).expect("ended");
        self.opened.page.receive(ended);
    }

    fn playing(&self) -> String {
        let path = self.opened.player().path().expect("clip");
        let name = Path::new(&path).file_stem().expect("name");
        name.to_string_lossy().into_owned()
    }
}

#[test]
fn an_extract_takes_the_place_of_its_clip_which_comes_back_as_it_was_left() {
    let test = Exported::new("player-extract");
    let (opened, shown) = (&test.opened, test.opened.player_shown());
    let page = opened.player();
    let left = || {
        let opened = page.opened.borrow();
        let opened = opened.as_ref().expect("clip");
        (opened.cut, opened.position(), opened.extract.clone())
    };
    page.change(|opened| {
        opened.move_edge(CutEdge::End, 0.5);
        opened.extract.name = "mine".into();
        opened.extract.precise = false;
        opened.extract.mixed = true;
        opened.seek(0.2);
    });
    let before = left();
    assert!(!shown.get_from_original());
    test.export();
    opened.work_done();
    assert_eq!(test.playing(), "mine");
    assert!(shown.get_open() && shown.get_from_original());
    assert!(shown.get_exported().contains("mine.mp4"));
    assert_ne!(left(), before);

    test.export();
    opened.work_done();
    assert_ne!(test.playing(), "mine", "an extract of the extract");
    shown.invoke_back_to_original();
    opened.work_done();
    assert_eq!(test.playing(), "mine");
    shown.invoke_back_to_original();
    opened.work_done();
    assert_eq!(test.playing(), "clip");
    assert_eq!(left(), before);
    assert_eq!(shown.get_extract_name(), "mine");
    assert!(!shown.get_from_original());
    assert_eq!(shown.get_exported(), "");
}

#[test]
fn an_extract_waits_for_the_mouse_to_let_go_of_the_clip() {
    let test = Exported::new("player-extract-held");
    let shown = test.opened.player_shown();
    shown.invoke_scrub_start(10.0, 100.0);
    test.export();
    test.opened.work_done();
    assert_eq!(test.playing(), "clip");
    shown.invoke_scrub_end();
    test.opened.screen.pass(200);
    assert_eq!(test.playing(), "clip_extrait");
}

#[test]
fn a_clip_that_is_gone_leaves_the_one_on_the_page_and_says_so() {
    let test = Exported::new("player-original-gone");
    let shown = test.opened.player_shown();
    test.export();
    test.opened.work_done();
    std::fs::remove_file(&test.clip).expect("removed");
    shown.invoke_back_to_original();
    test.opened.work_done();
    assert_eq!(test.playing(), "clip_extrait");
    assert_ne!(shown.get_error(), "");
    assert!(shown.get_from_original());
}

#[test]
fn an_extract_loaded_in_full_screen_stays_in_full_screen() {
    let test = Exported::new("player-extract-fullscreen");
    test.opened.player().toggle_fullscreen();
    test.export();
    test.opened.work_done();
    assert_eq!(test.playing(), "clip_extrait");
    assert!(test.opened.player_shown().get_fullscreen());
}

#[test]
fn the_way_back_to_the_original_fits_and_gives_the_focus_back() {
    let test = Exported::new("player-extract-fits");
    let opened = &test.opened;
    test.export();
    opened.work_done();
    opened.resize(900, 600);
    opened.assert_every_language_fits(&test.app);
    let back = opened.item(AccessibleRole::Button, "Revenir à l'original");
    assert!(ask_focus(opened.window(), &back));
    opened.press(" ");
    opened.work_done();
    assert_eq!(test.playing(), "clip");
    let options = opened.item(AccessibleRole::Button, "Options");
    assert!(has_focus(opened.window(), &options));
}

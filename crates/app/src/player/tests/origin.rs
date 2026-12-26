use std::path::{Path, PathBuf};

use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::view::navigation::Move;

use super::super::state::Wave;
use super::*;

// The window lets go of the app before the app ends.
pub struct Exported {
    pub opened: OnScreen,
    pub app: TestApp,
    pub clip: PathBuf,
}

impl Exported {
    pub fn new(name: &str) -> Self {
        Self::on(TestApp::new(name))
    }

    fn on_a_clip_with_sound(name: &str) -> Self {
        let app = TestApp::new(name);
        let clip = app.video_clip_with_sound("clip");
        Self::of(app, clip)
    }

    pub fn on(app: TestApp) -> Self {
        let clip = app.video_clip("clip");
        Self::of(app, clip)
    }

    fn of(app: TestApp, clip: PathBuf) -> Self {
        app.open_library();
        let opened = OnScreen::at(&app, Place::Gallery);
        let found = ClipToPlay::read(&app.core, &clip.to_string_lossy(), false);
        opened.page.clip_found(found);
        opened.settle();
        Self { opened, app, clip }
    }

    pub fn export(&self) {
        self.write(|shown| shown.invoke_export());
    }

    pub fn replace(&self) {
        self.write(|shown| shown.invoke_replace_original(true));
    }

    pub fn write(&self, asks: impl FnOnce(Shown<'_>)) {
        self.app.shell.clear();
        asks(self.opened.player_shown());
        self.opened.work_done();
        let ended = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
        self.app.shell.wait_for(ended);
        let events = self.app.shell.events();
        let ended = events.into_iter().find(ended).expect("ended");
        self.opened.page.receive(ended);
    }

    pub fn playing(&self) -> String {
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

// From the status page, through the gallery, to the extract of the clip.
fn extract_from_the_gallery(name: &str) -> Exported {
    let test = Exported::new(name);
    test.export();
    test.opened.work_done();
    assert_eq!(test.playing(), "clip_extrait");
    test
}

fn removed(test: &Exported, path: &str) {
    let change = LibraryChange {
        removed: vec![path.to_owned()],
    };
    let page = &test.opened.page;
    page.receive(AppEvent::LibraryChanged(change));
    test.opened.work_done();
}

fn goes(test: &Exported, step: Move) -> (Place, bool) {
    test.opened.page.retrace(step);
    test.opened.work_done();
    let shell = Shell::get(test.opened.page.ui());
    (shell.get_view(), test.opened.player_shown().get_open())
}

#[test]
fn an_extract_that_is_closed_is_the_one_that_comes_again() {
    let test = extract_from_the_gallery("player-extract-again");
    assert_eq!(goes(&test, Move::Back), (Place::Gallery, false));
    assert_eq!(goes(&test, Move::Forward), (Place::Gallery, true));
    assert_eq!(test.playing(), "clip_extrait");
}

#[test]
fn an_extract_whose_original_is_gone_still_gives_way_to_the_gallery() {
    let test = extract_from_the_gallery("player-extract-orphan");
    removed(&test, &test.clip.to_string_lossy());
    assert_eq!(goes(&test, Move::Back), (Place::Gallery, false));
    assert_eq!(goes(&test, Move::Back), (Place::Status, false));
}

#[test]
fn an_extract_put_in_the_bin_leaves_no_step_behind() {
    let test = extract_from_the_gallery("player-extract-binned");
    test.opened.player_shown().invoke_trash();
    test.opened.work_done();
    assert!(!test.opened.player_shown().get_open());
    assert_eq!(goes(&test, Move::Back), (Place::Status, false));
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

#[test]
fn an_extract_that_replaces_its_clip_is_shown_under_the_same_name() {
    let test = Exported::new("player-replace");
    let (opened, shown) = (&test.opened, test.opened.player_shown());
    let page = opened.player();
    page.change(|opened| {
        opened.move_edge(CutEdge::End, 0.5);
        opened.mix_unsaved = true;
    });
    test.replace();
    opened.work_done();
    assert_eq!(test.playing(), "clip");
    assert!(shown.get_exported().contains("remplacé"));
    assert!(!shown.get_from_original(), "there is no original any more");
    let clip = page.opened.borrow();
    let clip = clip.as_ref().expect("clip");
    assert!(clip.duration < 0.8 && !clip.released);
    assert_eq!(test.app.shell.recycled().len(), 1);
}

#[test]
fn a_player_lets_go_of_its_clip_until_the_end_of_the_replacement() {
    let test = Exported::new("player-replace-released");
    let page = test.opened.player();
    let released = || page.opened.borrow().as_ref().expect("clip").released;
    let path = test.clip.to_string_lossy().into_owned();
    page.release("C:/clips/other.mp4");
    assert!(!released());
    page.change(|opened| {
        opened.media.start(Box::new(FakePlayer::default()));
        opened.waves = vec![Wave::Waiting];
    });
    test.opened
        .page
        .receive(AppEvent::ExportReplaces(path.clone()));
    assert!(released());
    page.change(|opened| assert!(!opened.media.is_open()));
    page.export_finished(ExportFinished {
        id: 9,
        source: path,
        path: None,
        replaced: false,
        error: Some(Localized::new("replace_in_use")),
        warnings: Vec::new(),
    });
    assert!(!released(), "even when another page asked for it");
    assert!(page.reading.borrow().is_none());
    test.opened.screen.pass(50);
    assert!(page.reading.borrow().is_some(), "the waves are read again");
}

#[test]
fn a_player_that_reads_the_clip_does_not_stop_its_replacement() {
    let test = Exported::new("player-replace-playing");
    let (page, shown) = (test.opened.player(), test.opened.player_shown());
    let playing = FakePlayer::holding(&test.clip);
    page.change(|opened| {
        opened.move_edge(CutEdge::End, 0.5);
        opened.media.start(Box::new(playing));
    });
    test.app.shell.clear();
    shown.invoke_replace_original(true);
    test.opened.work_done();
    let asks = |event: &AppEvent| matches!(event, AppEvent::ExportReplaces(_));
    let ends = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
    for wanted in [&asks as &dyn Fn(&AppEvent) -> bool, &ends] {
        test.app.shell.wait_for(wanted);
        let events = test.app.shell.events().into_iter();
        let event = events.into_iter().find(|event| wanted(event));
        let event = event.expect("event");
        test.opened.page.receive(event.clone());
        let released = page.opened.borrow().as_ref().expect("clip").released;
        assert_eq!(released, asks(&event));
    }
    test.opened.work_done();
    assert_eq!(shown.get_export_error(), "");
    let opened = page.opened.borrow();
    let opened = opened.as_ref().expect("clip");
    assert!(opened.export.replaced && opened.duration < 0.8 && !opened.released);
}

#[test]
fn a_volume_changed_during_a_replacement_does_not_go_on_the_extract() {
    let test = Exported::on_a_clip_with_sound("player-replace-volume");
    let page = test.opened.player();
    let path = test.clip.to_string_lossy().into_owned();
    page.release(&path);
    test.opened.player_shown().invoke_set_volume(0, 50.0);
    assert!(page.opened.borrow().as_ref().expect("clip").mix_unsaved);
    page.export_finished(ExportFinished {
        id: 9,
        source: path.clone(),
        path: Some(path.clone()),
        replaced: true,
        error: None,
        warnings: Vec::new(),
    });
    test.opened.work_done();
    test.opened.screen.pass(1_000);
    test.opened.work_done();
    assert_eq!(test.app.core.clip_mix(&path).expect("mix"), None);
}

#[test]
fn a_replaced_clip_that_can_not_be_read_again_still_reads_its_waves() {
    let test = Exported::new("player-replace-unread");
    let page = test.opened.player();
    let path = test.clip.to_string_lossy().into_owned();
    page.change(|opened| opened.waves = vec![Wave::Waiting]);
    page.release(&path);
    std::fs::remove_file(&test.clip).expect("removed");
    page.export_finished(ExportFinished {
        id: 9,
        source: path.clone(),
        path: Some(path),
        replaced: true,
        error: None,
        warnings: Vec::new(),
    });
    test.opened.work_done();
    assert_ne!(test.opened.player_shown().get_error(), "");
    assert!(page.reading.borrow().is_some());
}

#[test]
fn a_refused_replacement_stays_said_once_the_copy_works() {
    let test = Exported::new("player-replace-copied");
    let shown = test.opened.player_shown();
    test.app.shell.refuse_recycle();
    test.replace();
    test.opened.work_done();
    let refused = shown.get_export_error();
    test.app.shell.refuse_copies(true);
    shown.invoke_copy_exported();
    test.opened.work_done();
    assert!(shown.get_export_error().starts_with(refused.as_str()));
    assert_ne!(shown.get_export_error(), refused);
    test.app.shell.refuse_copies(false);
    shown.invoke_copy_exported();
    test.opened.work_done();
    assert!(shown.get_copied());
    assert_eq!(shown.get_export_error(), refused);
}

#[test]
fn a_replacement_that_fails_opens_the_extract_and_says_why() {
    let test = Exported::new("player-replace-refused");
    let shown = test.opened.player_shown();
    test.app.shell.refuse_recycle();
    test.replace();
    test.opened.work_done();
    assert_eq!(test.playing(), "clip_extrait");
    assert!(shown.get_export_error().contains("Corbeille"));
    shown.invoke_back_to_original();
    test.opened.work_done();
    assert_eq!(test.playing(), "clip");
}

#[test]
fn a_search_that_waits_for_its_image_ends_when_the_player_lets_go_of_the_clip() {
    let test = Exported::new("player-replace-search");
    let page = test.opened.player();
    let shown = test.opened.player_shown();
    page.change(|opened| opened.media.start(Box::new(FakePlayer::default())));
    shown.invoke_scrub_start(10.0, 100.0);
    shown.invoke_scrub_end();
    let searching = || {
        page.opened
            .borrow()
            .as_ref()
            .expect("clip")
            .scrub
            .scrubbing()
    };
    assert!(searching());
    let path = test.clip.to_string_lossy().into_owned();
    test.opened.page.receive(AppEvent::ExportReplaces(path));
    assert!(!searching());
}

use palaclips_app_core::AppEvent;
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::testing::TestApp;
use palaclips_app_core::view::leave_guard::PendingChange;

use slint::platform::Key;

use super::*;
use crate::testing::Opened;
use crate::ui::{Place, Player};

struct Way {
    opened: Opened,
    app: TestApp,
    clip: String,
}

impl Way {
    fn new(name: &str) -> Self {
        let app = TestApp::new(name);
        let clip = app.clip("way").to_string_lossy().into_owned();
        app.open_library();
        let opened = Opened::at(&app, Place::Status);
        Self { opened, app, clip }
    }

    fn shell(&self) -> Shell<'_> {
        Shell::get(self.opened.page.ui())
    }

    fn open_view(&self, place: Place) {
        self.shell().invoke_open_view(place);
        self.opened.work_done();
    }

    fn open_clip(&self) {
        self.opened.page.open_clip(self.clip.clone());
        self.opened.work_done();
        assert!(self.plays());
    }

    fn goes(&self, step: Move) -> (Place, bool) {
        self.opened.page.retrace(step);
        self.opened.work_done();
        (self.shell().get_view(), self.plays())
    }

    fn player(&self) -> Player<'_> {
        Player::get(self.opened.page.ui())
    }

    fn plays(&self) -> bool {
        self.player().get_open()
    }
}

#[test]
fn a_clip_goes_back_to_its_page_and_comes_again() {
    let way = Way::new("moves-clip");
    for from in [Place::Gallery, Place::Status, Place::Audio] {
        way.open_view(from);
        way.open_clip();
        assert_eq!(way.goes(Move::Back), (from, false));
        assert_eq!(way.goes(Move::Forward), (Place::Gallery, true));
        assert_eq!(way.goes(Move::Back), (from, false));
    }
}

#[test]
fn a_clip_closed_with_its_button_comes_again_too() {
    let way = Way::new("moves-closed");
    way.open_view(Place::Gallery);
    way.open_clip();
    way.player().invoke_back();
    way.opened.work_done();
    assert!(!way.plays());
    assert_eq!(way.goes(Move::Forward), (Place::Gallery, true));
}

#[test]
fn the_first_step_back_only_leaves_the_full_screen() {
    let way = Way::new("moves-fullscreen");
    way.open_view(Place::Gallery);
    way.open_clip();
    way.player().invoke_toggle_fullscreen();
    way.opened.settle();
    assert!(way.player().get_fullscreen());
    assert_eq!(way.goes(Move::Back), (Place::Gallery, true));
    assert!(!way.player().get_fullscreen());
    assert_eq!(way.goes(Move::Back), (Place::Gallery, false));
}

#[test]
fn pages_are_walked_back_then_forward_up_to_each_end() {
    let way = Way::new("moves-pages");
    way.open_view(Place::Audio);
    way.open_view(Place::Compress);
    assert_eq!(way.goes(Move::Forward).0, Place::Compress, "nothing there");
    assert_eq!(way.goes(Move::Back).0, Place::Audio);
    assert_eq!(way.goes(Move::Back).0, Place::Status);
    assert_eq!(way.goes(Move::Back).0, Place::Status, "nothing there");
    assert_eq!(way.goes(Move::Forward).0, Place::Audio);
}

#[test]
fn changes_that_wait_are_asked_about_first() {
    let way = Way::new("moves-draft");
    way.open_view(Place::Audio);
    let change = PendingChange {
        page: "nav.audio",
        restarts: false,
        recording: false,
    };
    way.opened.page.leaving.expect_a_change(change);
    assert_eq!(way.goes(Move::Back).0, Place::Audio);
    assert!(way.shell().get_leave().open);
    assert_eq!(way.goes(Move::Back).0, Place::Audio, "a question is open");
    way.shell().invoke_discard();
    way.opened.work_done();
    assert_eq!(way.shell().get_view(), Place::Status);
    assert_eq!(way.goes(Move::Forward).0, Place::Audio);
}

#[test]
fn a_clip_that_comes_again_waits_for_the_changes_too() {
    let way = Way::new("moves-draft-clip");
    way.open_view(Place::Audio);
    way.open_clip();
    assert_eq!(way.goes(Move::Back), (Place::Audio, false));
    let change = PendingChange {
        page: "nav.audio",
        restarts: false,
        recording: false,
    };
    way.opened.page.leaving.expect_a_change(change);
    assert_eq!(way.goes(Move::Forward), (Place::Audio, false));
    assert!(way.shell().get_leave().open);
    way.shell().invoke_stay();
    way.opened.work_done();
    assert!(!way.shell().get_leave().open);
    assert_eq!(way.goes(Move::Forward), (Place::Audio, false));
    way.shell().invoke_discard();
    way.opened.work_done();
    assert!(way.plays());
    assert_eq!(way.goes(Move::Back), (Place::Audio, false));
}

#[test]
fn a_name_being_typed_is_kept_when_a_side_button_leaves_it() {
    let way = Way::new("moves-typing");
    way.open_view(Place::Gallery);
    way.open_clip();
    assert_eq!(way.goes(Move::Back), (Place::Gallery, false));
    way.opened.press(Key::F2);
    way.opened.press("x");
    assert!(way.opened.page.gallery().is_renaming());
    assert_eq!(way.goes(Move::Forward), (Place::Gallery, false));
    assert_eq!(way.goes(Move::Forward), (Place::Gallery, true));
    let playing = way.opened.page.player().path().expect("clip");
    assert!(playing.ends_with("x.mp4"), "{playing}");
}

#[test]
fn nothing_moves_behind_a_menu() {
    let way = Way::new("moves-menu");
    way.open_view(Place::Audio);
    let modal = Modal::get(way.opened.page.ui());
    modal.set_menu(true);
    assert_eq!(way.goes(Move::Back).0, Place::Audio);
    modal.set_menu(false);
    assert_eq!(way.goes(Move::Back).0, Place::Status);
}

#[test]
fn nothing_moves_during_the_first_launch() {
    let app = TestApp::new("moves-first-launch");
    let opened = Opened::first_launch(&app);
    opened.page.retrace(Move::Back);
    opened.settle();
    assert!(opened.page.onboarding().is_open());
}

#[test]
fn a_clip_that_cannot_be_read_any_more_is_said_once_then_passed_over() {
    let way = Way::new("moves-gone");
    way.open_view(Place::Audio);
    way.open_clip();
    way.open_view(Place::Compress);
    way.app.stop_watching();
    std::fs::remove_file(&way.clip).expect("remove");
    assert_eq!(way.goes(Move::Back), (Place::Compress, false));
    assert_eq!(way.goes(Move::Back), (Place::Audio, false));
}

#[test]
fn a_clip_on_a_drive_that_went_away_does_not_block_the_way_back() {
    let way = Way::new("moves-unplugged");
    way.open_view(Place::Audio);
    way.open_clip();
    way.open_view(Place::Compress);
    way.app.lose_clips_dir();
    assert_eq!(way.goes(Move::Back), (Place::Compress, false));
    assert_eq!(way.goes(Move::Back), (Place::Audio, false));
}

#[test]
fn a_renamed_clip_comes_again_under_its_new_name() {
    let way = Way::new("moves-renamed");
    way.open_view(Place::Gallery);
    way.open_clip();
    assert_eq!(way.goes(Move::Back), (Place::Gallery, false));
    let renamed = way.app.core.rename_clip(&way.clip, "other");
    let path = renamed.as_ref().expect("rename").path.clone();
    way.opened.page.gallery().name_changed(&way.clip, renamed);
    assert_eq!(way.goes(Move::Forward), (Place::Gallery, true));
    assert_eq!(way.opened.page.player().path(), Some(path));
}

#[test]
fn a_clip_on_its_way_to_the_bin_does_not_come_again() {
    let way = Way::new("moves-binned");
    way.open_view(Place::Gallery);
    way.open_clip();
    assert_eq!(way.goes(Move::Back), (Place::Gallery, false));
    let clip = way.app.core.get_clip(&way.clip).expect("clip");
    way.opened.page.gallery().trash_played(&clip);
    assert!(way.opened.page.gallery().throws_away(&way.clip));
    assert_eq!(way.goes(Move::Forward), (Place::Gallery, false));
}

#[test]
fn a_clip_taken_out_of_the_library_is_passed_over() {
    let way = Way::new("moves-removed");
    way.open_view(Place::Audio);
    way.open_clip();
    way.open_view(Place::Compress);
    way.opened
        .page
        .receive(AppEvent::LibraryChanged(LibraryChange {
            removed: vec![way.clip.clone()],
        }));
    assert_eq!(way.goes(Move::Back), (Place::Audio, false));
}

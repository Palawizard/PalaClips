use std::path::{Path, PathBuf};

use palaclips_app_core::AppEvent;
use palaclips_app_core::compress::JobState;
use palaclips_app_core::settings::DiscordPlan;
use palaclips_app_core::testing::{TestApp, delete_once_free};
use slint::platform::{Key, PointerEventButton};
use slint::private_unstable_api::re_exports::AccessibleRole;

use super::*;
use crate::testing::{Opened, ask_focus, inside, label, read_without_a_role};
use crate::ui::{Gallery, Place, Shell, Status};

const BUTTON: AccessibleRole = AccessibleRole::Button;
const CARD: AccessibleRole = AccessibleRole::ListItem;
const NAME: &str = "Copier pour Discord";

// The window lets go of the app before the app ends.
struct Copying {
    opened: Opened,
    app: TestApp,
    clip: PathBuf,
}

impl Copying {
    fn at(name: &str, place: Place) -> Self {
        let app = TestApp::with_engine(name);
        app.use_software_encoders();
        let clip = app.video_clip("ace");
        Self::of(app, clip, place)
    }

    // Nothing leaves the queue: the test says how the copies move.
    fn held(name: &str, place: Place) -> Self {
        let app = TestApp::new(name);
        app.held_job("other.mp4", JobState::Queued);
        let clip = app.video_clip("ace");
        app.video_clip("win");
        Self::of(app, clip, place)
    }

    fn of(app: TestApp, clip: PathBuf, place: Place) -> Self {
        app.open_library();
        let opened = Opened::at(&app, place);
        opened.page.status().load_library();
        opened.work_done();
        opened.settle();
        app.shell.clear();
        Self { opened, app, clip }
    }

    fn shown(&self) -> Discord<'_> {
        Discord::get(self.opened.page.ui())
    }

    fn copy(&self, path: &Path) {
        self.shown()
            .invoke_copy(path.to_string_lossy().as_ref().into());
        self.opened.work_done();
    }

    // The button of the card, only there while the mouse is over it.
    fn click_the_button(&self, card: &str) {
        let card = self.opened.item(CARD, card);
        let over = inside(&card, 0.1, 0.9);
        self.opened.click(over, PointerEventButton::Middle);
        let (left, right) = (inside(&card, 0.0, 0.0), inside(&card, 1.0, 1.0));
        let buttons = self.opened.items(BUTTON).into_iter();
        let buttons = buttons.filter(|item| label(item) == NAME);
        let mut middles = buttons.map(|item| inside(&item, 0.5, 0.5));
        let of_card = |place: &(f32, f32)| {
            (left.0..right.0).contains(&place.0) && (left.1..right.1).contains(&place.1)
        };
        let middle = middles.find(of_card).expect("button of the card");
        self.opened.click(middle, PointerEventButton::Left);
        self.opened.work_done();
    }

    fn tell(&self) {
        for event in self.app.shell.events() {
            if matches!(event, AppEvent::CompressChanged(_)) {
                self.opened.page.receive(event);
            }
        }
        self.app.shell.clear();
        self.opened.settle();
    }

    fn ended(&self) -> CompressJob {
        let ends =
            |event: &AppEvent| matches!(event, AppEvent::CompressChanged(job) if job.is_finished());
        self.app.shell.wait_for(ends);
        self.tell();
        self.app.core.compress_jobs().pop().expect("job")
    }

    // Whether each copy asked for so far was given up.
    fn cancelled(&self) -> Vec<bool> {
        let jobs = self.app.core.compress_jobs().into_iter();
        let copies = jobs.filter(|job| job.asked.is_some());
        let cancelled = copies.map(|job| matches!(job.state, JobState::Cancelled));
        cancelled.collect()
    }
}

fn written(job: &CompressJob) -> (PathBuf, u64) {
    match &job.state {
        JobState::Done { path, bytes, .. } => (path.into(), *bytes),
        state => panic!("{state:?}"),
    }
}

fn the_button_copies_the_clip(name: &str, place: Place) {
    let test = Copying::at(name, place);
    test.click_the_button("ace");
    assert!(test.shown().get_running());
    assert_eq!(test.shown().get_text(), "Copie de ace.mp4 pour Discord");
    test.opened.item(BUTTON, "Annuler");
    let (copy, _) = written(&test.ended());
    assert_eq!(test.app.shell.copied(), [vec![copy.clone()]]);
    assert!(copy.starts_with(test.app.dir.join("copies")));
    assert!(!test.shown().get_running());
    let told = test.shown().get_text();
    assert!(told.starts_with("Compressé et copié : ace"), "{told}");
    assert!(!test.opened.page.player().is_open(), "the card stays shut");
    assert!(test.app.shell.notices().is_empty(), "the page says it");
    assert_eq!(read_without_a_role(test.opened.window()), [""; 0]);
    test.opened.screen.pass(7000);
    test.opened.settle();
    assert!(!test.shown().get_shown(), "told for a moment");
}

#[test]
fn the_button_of_a_card_copies_its_clip_in_the_gallery() {
    the_button_copies_the_clip("discord-gallery", Place::Gallery);
}

#[test]
fn the_button_of_a_card_copies_its_clip_among_the_last_clips() {
    the_button_copies_the_clip("discord-status", Place::Status);
}

#[test]
fn a_clip_above_the_limit_is_compressed_below_it_before_it_is_copied() {
    let app = TestApp::with_engine("discord-too-large");
    app.use_software_encoders();
    let clip = app.video_clip("ace");
    let file = std::fs::OpenOptions::new().write(true).open(&clip);
    file.expect("clip").set_len(21_000_000).expect("longer");
    let test = Copying::of(app, clip, Place::Gallery);
    test.copy(&test.clip);
    let job = test.ended();
    assert_eq!((job.target_bytes, job.plan.copy_bytes), (20_000_000, None));
    let (copy, bytes) = written(&job);
    let size = std::fs::metadata(&copy).expect("copy").len();
    assert!(size == bytes && size < 20_000_000, "{size}");
    assert_eq!(test.app.shell.copied(), [vec![copy]]);
}

#[test]
fn each_plan_gives_its_own_limit() {
    let test = Copying::held("discord-plans", Place::Gallery);
    for (plan, bytes) in [
        (DiscordPlan::NitroBasic, 50_000_000),
        (DiscordPlan::Nitro, 1_000_000_000),
        (DiscordPlan::Free, 20_000_000),
    ] {
        let saved = test.app.core.update(|settings| settings.discord = plan);
        saved.expect("settings");
        test.copy(&test.clip);
        let job = test.app.core.compress_jobs().pop().expect("job");
        assert_eq!(job.target_bytes, bytes);
        test.tell();
        test.shown().invoke_cancel();
        test.tell();
    }
}

fn the_menu_copies_the_clip(name: &str, place: Place) {
    let test = Copying::held(name, place);
    let card = inside(&test.opened.item(CARD, "ace"), 0.5, 0.3);
    test.opened.click(card, PointerEventButton::Right);
    let row = inside(&test.opened.item(CARD, NAME), 0.5, 0.5);
    test.opened.click(row, PointerEventButton::Left);
    test.opened.work_done();
    assert_eq!(test.cancelled(), [false]);
    assert_eq!(test.shown().get_text(), "Copie de ace.mp4 pour Discord");
}

#[test]
fn the_menu_of_the_gallery_copies_a_clip_like_the_button() {
    the_menu_copies_the_clip("discord-menu", Place::Gallery);
}

#[test]
fn the_menu_of_the_last_clips_copies_a_clip_like_the_button() {
    the_menu_copies_the_clip("discord-recent-menu", Place::Status);
}

#[test]
fn another_clip_replaces_the_copy_that_waits_and_the_same_one_changes_nothing() {
    let test = Copying::held("discord-replaced", Place::Gallery);
    test.copy(&test.clip);
    test.copy(&test.clip);
    test.tell();
    assert_eq!(test.cancelled(), [false]);
    assert_eq!(test.shown().get_waiting(), "En attente");
    test.copy(&test.clip.with_file_name("win.mp4"));
    test.tell();
    assert_eq!(test.cancelled(), [true, false]);
    assert!(test.shown().get_running());
    assert_eq!(test.shown().get_text(), "Copie de win.mp4 pour Discord");
}

fn cancelling_gives_the_focus_back(name: &str, place: Place) {
    let test = Copying::held(name, place);
    test.click_the_button("ace");
    test.tell();
    let cancel = test.opened.item(BUTTON, "Annuler");
    assert!(ask_focus(test.opened.window(), &cancel));
    test.opened.press(Key::Return);
    test.tell();
    assert_eq!(test.cancelled(), [true]);
    assert_eq!(test.shown().get_text(), "Compression annulée.");
    test.opened.assert_focus(CARD, "ace");
}

#[test]
fn a_copy_cancelled_in_the_gallery_gives_the_focus_back_to_its_clip() {
    cancelling_gives_the_focus_back("discord-cancelled", Place::Gallery);
}

#[test]
fn a_copy_cancelled_among_the_last_clips_gives_the_focus_back_to_its_clip() {
    cancelling_gives_the_focus_back("discord-recent-cancelled", Place::Status);
}

#[test]
fn a_copy_that_cannot_start_or_be_pasted_is_told_as_an_error_of_the_page() {
    let test = Copying::at("discord-refused", Place::Gallery);
    let error = || Gallery::get(test.opened.page.ui()).get_error();
    test.app.shell.refuse_copies(true);
    test.copy(&test.clip);
    test.ended();
    assert!(error().contains("presse-papiers"), "{}", error());
    assert!(!test.shown().get_shown());
    delete_once_free(&test.clip);
    Shell::get(test.opened.page.ui()).invoke_open_view(Place::Status);
    test.copy(&test.clip);
    assert!(!test.shown().get_shown());
    assert_ne!(Status::get(test.opened.page.ui()).get_notice(), "");
}

#[test]
fn a_copy_that_ends_out_of_sight_is_announced() {
    let test = Copying::at("discord-away", Place::Gallery);
    Shell::get(test.opened.page.ui()).invoke_open_view(Place::Compress);
    test.copy(&test.clip);
    test.ended();
    assert_eq!(test.app.shell.notices().len(), 1, "on another page");
    Shell::get(test.opened.page.ui()).invoke_open_view(Place::Gallery);
    window::BEHIND.set(true);
    test.app.shell.clear();
    test.copy(&test.clip);
    test.ended();
    window::BEHIND.set(false);
    assert_eq!(test.app.shell.notices().len(), 2, "behind another window");
}

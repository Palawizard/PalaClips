use std::path::{Path, PathBuf};

use palaclips_app_core::AppEvent;
use palaclips_app_core::compress::JobState;
use palaclips_app_core::settings::DiscordPlan;
use palaclips_app_core::testing::{TestApp, delete_once_free};
use palaclips_engine::events::Localized;
use slint::Model;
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
    place: Place,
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
        Self {
            opened,
            app,
            clip,
            place,
        }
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
                window::receive(event);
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

    // The last copy, moved as the queue would do it.
    fn moves(&self, state: JobState) {
        let last = self.app.core.compress_jobs().pop().expect("job");
        self.moves_job(last.id, state);
    }

    fn moves_job(&self, id: u32, state: JobState) {
        let job = self.app.move_job(id, state);
        window::receive(AppEvent::CompressChanged(job));
        self.opened.settle();
    }

    fn reopen(&mut self) {
        self.opened.reopen(&self.app, self.place);
        self.opened.settle();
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
    let other = test.app.core.compress_jobs().pop().expect("job");
    let of_player = test.app.held_copy("played.mp4", JobState::Queued);
    test.copy(&test.clip);
    test.copy(&test.clip);
    test.tell();
    assert_eq!(test.cancelled(), [false, false]);
    assert_eq!(test.shown().get_waiting(), "En attente");
    test.copy(&test.clip.with_file_name("win.mp4"));
    test.tell();
    assert_eq!(test.cancelled(), [false, true, false], "not the player's");
    let jobs = test.app.core.compress_jobs();
    let waits = |id| {
        jobs.iter()
            .any(|job| job.id == id && matches!(job.state, JobState::Queued))
    };
    assert!(waits(other.id) && waits(of_player.id));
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
    let notice = Status::get(test.opened.page.ui()).get_notice();
    assert!(notice.starts_with("ace.mp4 : "), "{notice}");
    assert_eq!(test.cancelled().len(), 1, "only the first one was queued");
}

#[test]
fn a_copy_that_works_takes_away_what_the_one_before_could_not_do() {
    let test = Copying::at("discord-again", Place::Gallery);
    let error = || Gallery::get(test.opened.page.ui()).get_error();
    test.app.shell.refuse_copies(true);
    test.click_the_button("ace");
    test.ended();
    assert_ne!(error(), "");
    test.app.shell.refuse_copies(false);
    test.click_the_button("ace");
    test.ended();
    assert_eq!(error(), "");
    assert!(test.shown().get_shown());
}

#[test]
fn a_copy_that_works_takes_away_the_notice_of_the_status_page() {
    let test = Copying::at("discord-again-status", Place::Status);
    let notice = || Status::get(test.opened.page.ui()).get_notice();
    test.app.shell.refuse_copies(true);
    test.copy(&test.clip);
    test.ended();
    assert_ne!(notice(), "");
    test.app.shell.refuse_copies(false);
    test.copy(&test.clip);
    test.ended();
    assert_eq!(notice(), "");
    assert!(test.shown().get_shown());
}

#[test]
fn the_end_of_a_replaced_copy_is_told_nowhere() {
    let test = Copying::held("discord-replaced-late", Place::Gallery);
    let failed = || JobState::Failed {
        error: Localized::new("over_target"),
    };
    let done = || JobState::Done {
        path: r"C:\copies\ace.mp4".into(),
        bytes: 9_800_000,
        attempts: 1,
        warnings: Vec::new(),
    };
    for (state, minimized) in [
        (failed(), false),
        (done(), false),
        (failed(), true),
        (done(), true),
    ] {
        test.copy(&test.clip);
        test.moves(JobState::Running {
            attempt: 1,
            fraction: 0.5,
        });
        let replaced = test.app.core.compress_jobs().pop().expect("job").id;
        test.copy(&test.clip.with_file_name("win.mp4"));
        test.tell();
        window::MINIMIZED.set(minimized);
        test.moves_job(replaced, state);
        window::MINIMIZED.set(false);
        assert_eq!(Gallery::get(test.opened.page.ui()).get_error(), "");
        assert!(test.app.shell.notices().is_empty());
        assert_eq!(test.shown().get_text(), "Copie de win.mp4 pour Discord");
        assert!(test.shown().get_done().abs() < f32::EPSILON);
    }
}

#[test]
fn the_line_follows_the_copy_and_leaves_when_it_fails() {
    let test = Copying::held("discord-progress", Place::Gallery);
    test.copy(&test.clip);
    test.moves(JobState::Running {
        attempt: 1,
        fraction: 0.5,
    });
    assert!((test.shown().get_done() - 0.5).abs() < f32::EPSILON);
    assert!(test.shown().get_percent().starts_with("50"));
    assert_eq!(test.shown().get_waiting(), "");
    test.opened.item(BUTTON, "Annuler");
    let error = Localized::new("over_target");
    test.moves(JobState::Failed { error });
    assert!(!test.shown().get_shown());
    let error = Gallery::get(test.opened.page.ui()).get_error();
    assert!(error.starts_with("ace.mp4 : Le fichier dépasse"), "{error}");
}

#[test]
fn a_copy_with_some_sound_missing_says_both() {
    let test = Copying::held("discord-warned", Place::Gallery);
    test.copy(&test.clip);
    test.moves(JobState::Done {
        path: r"C:\copies\ace.mp4".into(),
        bytes: 9_800_000,
        attempts: 1,
        warnings: vec![Localized::new("compress_sound_late")],
    });
    let told = test.shown().get_text();
    assert!(told.starts_with("Compressé et copié : ace"), "{told}");
    assert_ne!(Gallery::get(test.opened.page.ui()).get_error(), "");
    assert!(test.app.shell.notices().is_empty(), "the line says it");
}

#[test]
fn a_window_closed_and_opened_again_still_follows_the_copy() {
    let mut test = Copying::held("discord-reopened", Place::Gallery);
    test.copy(&test.clip);
    test.reopen();
    assert_eq!(test.shown().get_text(), "Copie de ace.mp4 pour Discord");
    assert!(test.shown().get_running());
    test.copy(&test.clip);
    assert_eq!(test.cancelled(), [false]);
    test.copy(&test.clip.with_file_name("win.mp4"));
    assert_eq!(test.cancelled(), [true, false]);
}

#[test]
fn a_copy_refused_behind_another_window_is_announced() {
    let test = Copying::held("discord-refused-away", Place::Gallery);
    delete_once_free(&test.clip);
    window::BEHIND.set(true);
    test.copy(&test.clip);
    window::BEHIND.set(false);
    let notices = test.app.shell.notices();
    assert!(matches!(&notices[..], [notice] if notice.body.starts_with("ace.mp4 : ")));
}

#[test]
fn a_copy_cancelled_on_the_status_page_without_its_clip_gives_the_focus_to_the_rail() {
    let test = Copying::held("discord-unlisted", Place::Status);
    let old = test.app.dir.join("old.mp4");
    std::fs::copy(&test.clip, &old).expect("copy");
    test.copy(&old);
    test.tell();
    let cancel = test.opened.item(BUTTON, "Annuler");
    assert!(ask_focus(test.opened.window(), &cancel));
    test.opened.press(Key::Return);
    test.tell();
    assert_eq!(test.cancelled(), [true]);
    test.opened.assert_focus(CARD, "État");
}

// The page goes away with the focus on its button to cancel.
fn leaves_the_button(test: &Copying, pages: &[Place]) {
    test.copy(&test.clip);
    test.tell();
    let cancel = test.opened.item(BUTTON, "Annuler");
    assert!(ask_focus(test.opened.window(), &cancel));
    for page in pages {
        Shell::get(test.opened.page.ui()).invoke_open_view(*page);
        test.opened.work_done();
        test.opened.settle();
    }
}

#[test]
fn a_copy_that_ends_on_another_page_leaves_the_focus_alone() {
    let test = Copying::held("discord-left", Place::Gallery);
    leaves_the_button(&test, &[Place::Status]);
    let other = test.opened.item(CARD, "Audio");
    assert!(ask_focus(test.opened.window(), &other));
    test.moves(JobState::Cancelled);
    test.opened.assert_focus(CARD, "Audio");
}

#[test]
fn a_copy_that_ends_during_a_search_leaves_the_focus_there() {
    let test = Copying::held("discord-search", Place::Gallery);
    leaves_the_button(&test, &[Place::Status, Place::Gallery]);
    let search = test.opened.item(AccessibleRole::TextInput, "Rechercher");
    assert!(ask_focus(test.opened.window(), &search));
    test.moves(JobState::Cancelled);
    test.opened
        .assert_focus(AccessibleRole::TextInput, "Rechercher");
}

#[test]
fn a_copy_given_up_before_the_page_knew_its_number_is_cancelled() {
    let mut test = Copying::held("discord-early", Place::Gallery);
    test.copy(&test.clip);
    test.shown().invoke_cancel();
    test.tell();
    assert_eq!(test.cancelled(), [true]);
    test.copy(&test.clip);
    test.copy(&test.clip.with_file_name("win.mp4"));
    test.reopen();
    assert_eq!(test.cancelled(), [true, true, false]);
    assert_eq!(test.shown().get_text(), "Copie de win.mp4 pour Discord");
}

#[test]
fn the_button_of_a_card_leaves_the_chosen_clips_alone() {
    let test = Copying::held("discord-selected", Place::Gallery);
    let win = inside(&test.opened.item(CARD, "win"), 0.1, 0.1);
    test.opened.click(win, PointerEventButton::Left);
    assert_eq!(Gallery::get(test.opened.page.ui()).get_selected(), 1);
    test.click_the_button("ace");
    assert_eq!(test.cancelled(), [false]);
    let job = test.app.core.compress_jobs().pop().expect("job");
    assert!(job.source.ends_with("ace.mp4"), "{}", job.source);
    let cards = Gallery::get(test.opened.page.ui()).get_cards();
    let cards = cards.iter();
    let chosen: Vec<_> = cards
        .filter(|card| card.selected)
        .map(|card| card.title)
        .collect();
    assert_eq!(chosen, ["win"]);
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
    window::MINIMIZED.set(true);
    test.copy(&test.clip);
    test.ended();
    window::MINIMIZED.set(false);
    assert_eq!(test.app.shell.notices().len(), 3, "minimized");
    Gallery::get(test.opened.page.ui()).invoke_open(test.clip.to_string_lossy().as_ref().into());
    test.opened.work_done();
    assert!(test.opened.page.player().is_open());
    test.copy(&test.clip);
    test.ended();
    assert_eq!(test.app.shell.notices().len(), 4, "behind the player");
}

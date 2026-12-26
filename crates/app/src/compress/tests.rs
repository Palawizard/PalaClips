use std::path::PathBuf;

use palaclips_app_core::AppEvent;
use palaclips_app_core::compress::JobState;
use palaclips_app_core::export::ExportFinished;
use palaclips_app_core::i18n::LanguageSetting;
use palaclips_app_core::testing::{TestApp, delete_once_free};
use palaclips_app_core::view::drafts::DraftRequest;
use slint::Model;
use slint::platform::{Key, PointerEventButton};
use slint::private_unstable_api::re_exports::AccessibleRole;

use super::*;
use crate::dialogs::{PICKED_VIDEOS, REFUSED};
use crate::testing::{Opened, inside, is_enabled, label, read_below, read_without_a_role};
use crate::ui::{Gallery, JobStage, Place, Shell};

mod jobs;
mod picker;

impl Opened {
    fn compress(&self) -> &Rc<CompressPage> {
        self.page.compress()
    }

    fn queue(&self) -> Compress<'_> {
        Compress::get(self.page.ui())
    }

    fn drafts(&self) -> Vec<DraftRow> {
        self.queue().get_drafts().iter().collect()
    }

    fn jobs(&self) -> Vec<JobRow> {
        self.queue().get_jobs().iter().collect()
    }

    fn rows(&self) -> Vec<String> {
        let list = self.item(AccessibleRole::List, "File d'attente");
        let rows = read_below(&list).into_iter();
        let rows = rows.filter(|item| item.accessible_role() == AccessibleRole::ListItem);
        rows.map(|item| label(&item)).collect()
    }

    fn drop_file(&self, path: &std::path::Path) {
        self.compress().dropped(path);
        self.planned();
    }

    // A video is read, then planned.
    fn planned(&self) {
        self.work_done();
        self.work_done();
    }

    // Half of a video cannot be copied as it is.
    fn add_half(&self, path: &std::path::Path) {
        self.compress().add(vec![DraftRequest {
            end_secs: Some(0.6),
            ..DraftRequest::whole(path.to_string_lossy().into_owned())
        }]);
        self.planned();
    }

    fn start_button(&self) -> bool {
        is_enabled(&self.item(AccessibleRole::Button, "Compresser ("))
    }
}

fn page(name: &str) -> (TestApp, Opened) {
    let app = TestApp::new(name);
    app.open_library();
    let opened = Opened::at(&app, Place::Compress);
    (app, opened)
}

#[test]
fn a_dropped_video_is_read_planned_then_compressed() {
    let app = TestApp::with_engine("compress-whole");
    let opened = Opened::at(&app, Place::Compress);
    assert!(!opened.start_button());
    let video = app.video_clip("ace");
    opened.compress().dropped(&video);
    opened.settle();
    assert!(opened.drafts()[0].probing);
    assert!(!opened.start_button(), "its plan is not known yet");
    opened.planned();
    let draft = opened.drafts().remove(0);
    assert!(!draft.probing && !draft.encoded && draft.error.is_empty());
    assert_ne!(draft.copied, "", "it is already small enough");
    assert_eq!(
        opened.rows(),
        [draft.label.to_string()],
        "a screen reader hears the whole row"
    );
    assert!(draft.label.contains("copie sans réencodage"));
    let folder = video.parent().expect("folder").to_string_lossy();
    let texts = opened.items(AccessibleRole::Text);
    let told = texts.iter().any(|text| label(text).contains(&*folder));
    assert!(told, "the folder is shown before anything is written");
    app.shell.clear();
    opened.click_on(AccessibleRole::Button, "Compresser (1)");
    opened.work_done();
    assert!(opened.drafts().is_empty() && opened.jobs().len() == 1);
    assert_eq!(opened.queue().get_destination(), "");
    opened.assert_focus(AccessibleRole::Text, "File d'attente");
    app.shell.wait_for(|event| {
        matches!(event, AppEvent::CompressChanged(job) if matches!(job.state, JobState::Done { .. }))
    });
    for event in app.shell.events() {
        if matches!(event, AppEvent::CompressChanged(_)) {
            opened.page.receive(event);
        }
    }
    opened.settle();
    assert_eq!(opened.jobs()[0].stage, JobStage::Done);
    assert!(opened.queue().get_finished().contains("ace.mp4"));
    opened.click_on(AccessibleRole::Button, "Copier");
    opened.work_done();
    assert!(opened.queue().get_copied());
    let copied = app.shell.copied().concat();
    assert!(copied.len() == 1 && copied[0].is_file() && copied[0] != video);
    assert_eq!(copied[0].parent(), video.parent());
    opened.screen.pass(20_000);
    assert!(!opened.queue().get_copied(), "said for a moment only");
}

#[test]
fn a_part_of_an_original_that_was_replaced_leaves_the_queue() {
    let (app, opened) = page("compress-replaced");
    let (clip, other) = (app.video_clip("clip"), app.video_clip("other"));
    opened.add_half(&clip);
    opened.add_half(&other);
    let ended = |replaced| ExportFinished {
        id: 1,
        source: clip.to_string_lossy().into_owned(),
        path: None,
        replaced,
        error: None,
        warnings: Vec::new(),
    };
    opened.page.receive(AppEvent::ExportFinished(ended(false)));
    assert_eq!(opened.drafts().len(), 2);
    opened.page.receive(AppEvent::ExportFinished(ended(true)));
    let left = opened.drafts();
    assert_eq!(left.len(), 1);
    assert!(left[0].name.contains("other"));
}

#[test]
fn only_videos_dropped_on_the_page_are_taken() {
    let (app, opened) = page("compress-drop");
    let video = app.video_clip("ace");
    let notes = app.dir.join("notes.txt");
    std::fs::write(&notes, "ace").expect("notes");
    opened.compress().files_over(true);
    assert!(opened.queue().get_dropping());
    opened.compress().files_over(false);
    assert!(!opened.queue().get_dropping());
    opened.compress().files_over(true);
    opened.drop_file(&notes);
    assert!(opened.drafts().is_empty() && !opened.queue().get_dropping());
    assert!(opened.queue().get_error().contains("notes.txt"));
    Shell::get(opened.page.ui()).invoke_open_view(Place::Gallery);
    opened.compress().files_over(true);
    assert!(!opened.queue().get_dropping(), "another page is shown");
    opened.drop_file(&video);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Compress);
    opened.settle();
    assert!(opened.drafts().is_empty());
    opened.drop_file(&video);
    assert_eq!(opened.drafts().len(), 1);
}

#[test]
fn the_chosen_files_are_added_and_a_dialog_that_fails_says_so() {
    let (app, opened) = page("compress-files");
    PICKED_VIDEOS.set(vec![app.video_clip("ace"), app.video_clip("clutch")]);
    opened.click_on(AccessibleRole::Button, "Choisir des fichiers");
    opened.planned();
    let names: Vec<_> = opened.drafts().iter().map(|row| row.name.clone()).collect();
    assert_eq!(names, ["ace.mp4", "clutch.mp4"]);
    assert_eq!(opened.queue().get_start_label(), "Compresser (2)");
    REFUSED.set(Some(Localized::new("internal_error")));
    opened.click_on(AccessibleRole::Button, "Choisir des fichiers");
    assert_ne!(opened.queue().get_error(), "");
    opened.click_on(AccessibleRole::Button, "Compresser (2)");
    assert_eq!(
        opened.queue().get_error(),
        "",
        "it was about something else"
    );
}

#[test]
fn a_file_that_cannot_be_read_says_why_and_leaves_the_queue() {
    let (app, opened) = page("compress-unreadable");
    let broken = app.dir.join("broken.mp4");
    std::fs::write(&broken, "not a video").expect("file");
    opened.drop_file(&broken);
    let draft = opened.drafts().remove(0);
    assert!(!draft.error.is_empty() && !draft.probing);
    assert!(draft.label.contains(draft.error.as_str()));
    assert!(!opened.start_button());
    opened.drop_file(&app.video_clip("ace"));
    assert_eq!(opened.queue().get_start_label(), "Compresser (1)");
    opened.click_on(AccessibleRole::Button, "Retirer broken.mp4");
    opened.assert_focus(AccessibleRole::Text, "File d'attente");
    opened.click_on(AccessibleRole::Button, "Retirer ace.mp4");
    assert!(opened.drafts().is_empty());
    opened.assert_focus(AccessibleRole::Button, "Choisir des clips");
}

#[test]
fn a_new_target_plans_every_video_again() {
    let (app, opened) = page("compress-options");
    opened.drop_file(&app.video_clip("ace"));
    opened.add_half(&app.video_clip("half"));
    let queue = opened.queue();
    assert_eq!((queue.get_preset(), queue.get_codec()), (0, 0));
    assert!(!queue.get_free() && queue.get_codec_help().is_empty());
    let half = opened.drafts().remove(1);
    assert!(half.encoded && half.copied.is_empty() && half.over.is_empty());
    assert_ne!((half.range.as_str(), half.quality.as_str()), ("", ""));
    opened.click_on(AccessibleRole::RadioButton, "Autre");
    assert!(queue.get_free());
    queue.invoke_pick_free(1);
    opened.work_done();
    queue.invoke_pick_kbps(half.key, 200_000);
    opened.settle();
    let row = opened.drafts().remove(1);
    assert_eq!(row.kbps, 200_000);
    assert!(row.over.contains("1 Mo") && row.estimate.is_empty() && row.quality.is_empty());
    assert!(row.label.contains(row.over.as_str()));
    opened.click_on(AccessibleRole::RadioButton, "AV1");
    assert_ne!(queue.get_codec_help(), "");
    opened.click_on(AccessibleRole::Switch, "Garder toutes les pistes");
    assert!(queue.get_all_tracks());
    opened.planned();
    assert_eq!(opened.drafts()[1].over, "", "its own rate again");
}

#[test]
fn what_is_in_the_queue_waits_while_another_page_is_shown() {
    let (app, opened) = page("compress-away");
    let (kept, gone) = (app.video_clip("ace"), app.video_clip("gone"));
    opened.drop_file(&kept);
    opened.drop_file(&gone);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Gallery);
    opened.settle();
    assert!(opened.drafts().is_empty(), "nothing is drawn for nobody");
    let removed = vec![gone.to_string_lossy().into_owned()];
    opened
        .page
        .receive(AppEvent::LibraryChanged(LibraryChange { removed }));
    Shell::get(opened.page.ui()).invoke_open_view(Place::Compress);
    opened.settle();
    let errors = opened.drafts().into_iter().map(|row| !row.error.is_empty());
    assert_eq!(errors.collect::<Vec<_>>(), [false, true]);
}

#[test]
fn a_compression_that_fails_while_another_page_is_shown_is_told_there() {
    let (app, opened) = page("compress-failed-away");
    let failed = JobState::Failed {
        error: Localized::new("disk_full"),
    };
    let job = app.held_job("ace.mp4", failed);
    opened.page.receive(AppEvent::CompressChanged(job.clone()));
    assert_eq!(Gallery::get(opened.page.ui()).get_error(), "");
    Shell::get(opened.page.ui()).invoke_open_view(Place::Gallery);
    opened.settle();
    opened.page.receive(AppEvent::CompressChanged(job));
    let told = Gallery::get(opened.page.ui()).get_error();
    assert!(
        told.contains("ace.mp4") && told.contains("disque"),
        "{told}"
    );
}

#[test]
fn a_clip_whose_muted_tracks_cannot_be_read_is_not_compressed_without_them() {
    let app = TestApp::new("compress-mix-unread");
    let opened = Opened::at(&app, Place::Compress);
    let clip = app.video_clip("ace");
    opened.drop_file(&clip);
    assert!(opened.drafts()[0].error.contains("se charge encore"));
    assert!(!opened.start_button());
    app.open_library();
    let back = LibraryChange {
        removed: Vec::new(),
    };
    opened.page.receive(AppEvent::LibraryChanged(back));
    opened.planned();
    assert!(opened.start_button(), "read again with its library");
    let elsewhere = app.dir.join("elsewhere.mp4");
    std::fs::copy(&clip, &elsewhere).expect("copy");
    opened.drop_file(&elsewhere);
    assert_eq!(opened.drafts()[1].error, "", "it is no clip of the library");
}

#[test]
fn a_video_gone_before_the_start_is_said_and_nothing_is_lost() {
    let (app, opened) = page("compress-gone");
    let video = app.video_clip("ace");
    opened.drop_file(&video);
    delete_once_free(&video);
    opened.click_on(AccessibleRole::Button, "Compresser (1)");
    opened.work_done();
    assert!(opened.queue().get_error().contains("ace.mp4"));
    assert_eq!((opened.drafts().len(), opened.jobs().len()), (1, 0));
    assert!(opened.start_button(), "it can be tried again");
    let folder = app.clips_dir().display().to_string();
    let texts = opened.items(AccessibleRole::Text);
    assert!(texts.iter().any(|text| label(text).contains(&folder)));
}

#[test]
fn a_screen_reader_can_give_the_focus_to_every_control() {
    let (app, opened) = page("compress-screen-reader");
    opened.add_half(&app.video_clip("half"));
    opened.queue().invoke_pick_preset(3);
    opened.planned();
    let mut done = app.held_job("C:\\Videos\\ace.mp4", JobState::Queued);
    done.state = JobState::Cancelled;
    opened.page.receive(AppEvent::CompressChanged(done));
    opened.settle();
    for (width, height) in [(1180, 760), (900, 600)] {
        opened.resize(width, height);
        assert!(opened.reach_every_control() > 20);
        assert_eq!(read_without_a_role(opened.window()), Vec::<String>::new());
    }
}

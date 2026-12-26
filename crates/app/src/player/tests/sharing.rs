use std::path::{Path, PathBuf};

use palaclips_app_core::compress::{CompressJob, JobState};

use super::origin::Exported;
use super::*;

impl Exported {
    // The cut forces a real encode. Some cards cannot encode the 64×64 fixture.
    fn cut_for_copy(name: &str) -> Self {
        let app = TestApp::with_engine(name);
        app.use_software_encoders();
        let test = Self::on(app);
        test.opened
            .player()
            .change(|opened| opened.move_edge(CutEdge::End, 0.6));
        test
    }

    // The menu of the button, down to one of its rows.
    fn choose(&self, row: usize) {
        self.opened.click_on(AccessibleRole::Button, "Compresser");
        for _ in 0..row {
            self.opened.press(Key::DownArrow);
        }
        self.opened.press(Key::Return);
        self.opened.settle();
    }

    fn follow(&self) -> CompressJob {
        self.opened.work_done();
        let ends =
            |event: &AppEvent| matches!(event, AppEvent::CompressChanged(job) if job.is_finished());
        self.app.shell.wait_for(ends);
        for event in self.app.shell.events() {
            if matches!(event, AppEvent::CompressChanged(_)) {
                self.opened.page.receive(event);
            }
        }
        self.opened.settle();
        self.app.core.compress_jobs().pop().expect("job")
    }

    fn files(&self) -> Vec<PathBuf> {
        let folder = self.clip.parent().expect("folder");
        let files = std::fs::read_dir(folder).expect("folder");
        files.map(|file| file.expect("file").path()).collect()
    }

    fn has(&self, name: &str) -> bool {
        let find = || self.opened.item(AccessibleRole::Button, name);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(find)).is_ok()
    }
}

fn result_of(job: &CompressJob) -> &Path {
    match &job.state {
        JobState::Done { path, .. } => Path::new(path),
        state => panic!("{state:?}"),
    }
}

#[test]
fn a_copy_goes_to_the_clipboard_and_leaves_nothing_among_the_clips() {
    let test = Exported::cut_for_copy("player-copy");
    let shown = test.opened.player_shown();
    test.choose(0);
    assert!(shown.get_exporting() && shown.get_open());
    let job = test.follow();
    let copy = result_of(&job);
    assert_eq!(test.app.shell.copied(), [vec![copy.to_path_buf()]]);
    assert!(copy.is_file() && copy.starts_with(test.app.dir.join("copies")));
    let probe = test.app.core.compress_probe(&copy.to_string_lossy());
    let length = probe.expect("copy").source.duration_secs;
    assert!((0.4..0.8).contains(&length), "{length}");
    assert_eq!(test.files(), std::slice::from_ref(&test.clip));
    let listed = test.app.core.list_clips(&Default::default());
    assert_eq!(listed.expect("clips").len(), 1);
    assert!(!shown.get_exporting() && shown.get_export_error().is_empty());
    assert!(
        shown
            .get_exported()
            .starts_with("Compressé et copié : clip_20MB.mp4")
    );
    assert!(!shown.get_shows_file());
    assert_eq!(test.playing(), "clip", "the player stays on its clip");
    shown.invoke_copy_exported();
    test.opened.work_done();
    assert_eq!(test.app.shell.copied().len(), 2);
    assert!(shown.get_copied());
}

#[test]
fn a_saved_compression_is_written_beside_the_clip() {
    let test = Exported::on(TestApp::with_engine("player-save"));
    let shown = test.opened.player_shown();
    test.choose(1);
    let job = test.follow();
    assert_eq!(result_of(&job), test.clip.with_file_name("clip_20MB.mp4"));
    assert_eq!(test.files().len(), 2);
    assert!(test.app.shell.copied().is_empty());
    assert!(
        shown
            .get_exported()
            .starts_with("Compressé : clip_20MB.mp4")
    );
    assert!(shown.get_shows_file());
    test.opened.assert_focus(AccessibleRole::Button, "Exporter");
}

#[test]
fn the_last_choice_opens_the_compression_page() {
    let test = Exported::new("player-compress-page");
    test.choose(2);
    assert!(!test.opened.player_shown().get_open());
    assert_eq!(
        Shell::get(test.opened.page.ui()).get_view(),
        Place::Compress
    );
    assert!(test.app.core.compress_jobs().is_empty());
}

#[test]
fn a_compression_that_fails_is_told_once_by_the_player_that_asked() {
    let test = Exported::new("player-share-refused");
    let shown = test.opened.player_shown();
    std::fs::remove_file(&test.clip).expect("remove");
    shown.invoke_share(true);
    assert!(shown.get_exporting());
    test.opened.work_done();
    assert!(!shown.get_exporting());
    assert!(!shown.get_export_error().is_empty());
    assert!(shown.get_error().is_empty());
}

#[test]
fn a_player_only_follows_its_own_compression_and_can_stop_it() {
    let test = Exported::new("player-share-cancelled");
    let shown = test.opened.player_shown();
    let waiting = test.app.held_job("other.mp4", JobState::Queued);
    test.opened.page.receive(AppEvent::CompressChanged(waiting));
    assert!(!shown.get_exporting(), "asked by someone else");
    shown.invoke_share(true);
    test.opened.work_done();
    let job = || test.app.core.compress_jobs().pop().expect("job");
    let moved = |job| test.opened.page.receive(AppEvent::CompressChanged(job));
    shown.invoke_cancel_export();
    assert!(shown.get_exporting(), "not known to the queue yet");
    moved(job());
    moved(job());
    assert!(matches!(job().state, JobState::Cancelled));
    assert!(!shown.get_exporting());
}

#[test]
fn a_copy_is_announced_only_when_the_player_no_longer_shows_it() {
    let test = Exported::cut_for_copy("player-copy-left");
    let page = test.opened.player();
    test.choose(0);
    test.follow();
    assert!(test.app.shell.notices().is_empty(), "the player says it");
    test.app.shell.clear();
    test.choose(0);
    test.opened.work_done();
    page.close();
    let job = test.follow();
    let notices = test.app.shell.notices();
    let [notice] = &notices[..] else {
        panic!("{notices:?}");
    };
    let copy = notice.copy.as_ref().expect("button");
    assert_eq!(copy.paths, [result_of(&job)]);
}

#[test]
fn a_copy_the_clipboard_refuses_is_said_beside_the_export_and_can_be_tried_again() {
    let test = Exported::cut_for_copy("player-copy-refused");
    let shown = test.opened.player_shown();
    test.app.shell.refuse_copies(true);
    test.choose(0);
    test.follow();
    assert!(
        shown
            .get_exported()
            .starts_with("Compressé : clip_20MB.mp4")
    );
    assert!(shown.get_export_error().contains("presse-papiers"));
    let try_again = || {
        shown.invoke_copy_exported();
        test.opened.work_done();
    };
    try_again();
    assert!(!shown.get_copied() && shown.get_error().is_empty());
    assert!(!shown.get_export_error().is_empty());
    test.app.shell.refuse_copies(false);
    try_again();
    assert!(shown.get_copied() && shown.get_export_error().is_empty());
    assert!(shown.get_exported().starts_with("Compressé et copié"));
}

#[test]
fn a_waiting_compression_says_so_and_holds_the_export() {
    let test = Exported::new("player-share-waits");
    let (opened, shown) = (&test.opened, test.opened.player_shown());
    test.app.held_job("other.mp4", JobState::Queued);
    shown.invoke_share(false);
    opened.work_done();
    let job = test.app.core.compress_jobs().pop().expect("job");
    opened.page.receive(AppEvent::CompressChanged(job));
    opened.settle();
    assert!(shown.get_waits());
    test.app.shell.clear();
    shown.invoke_export();
    opened.work_done();
    let finished = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
    assert!(!test.app.shell.events().iter().any(finished));
    assert!(test.has("Annuler") && !test.has("Compresser"));
    opened.resize(900, 600);
    opened.assert_every_language_fits(&test.app);
}

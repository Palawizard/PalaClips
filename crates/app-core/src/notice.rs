use std::path::{Path, PathBuf};

use palaclips_engine::chime::Sound;
use palaclips_engine::events::Localized;

use crate::actions::CLIP_INCOMPLETE;
use crate::compress::{CompressJob, JobState};
use crate::export::ExportFinished;
use crate::joining::JoinFinished;
use crate::view::drafts::file_name;
use crate::view::format::bytes;
use crate::{AppCore, AppEvent, i18n};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opens {
    Status,
    Compress,
    Clip(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyButton {
    pub label: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    pub opens: Opens,
    pub copy: Option<CopyButton>,
}

// What someone sees of the window when a work ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    Closed,
    Minimized,
    Behind,
    Front,
}

impl Sight {
    fn shows_the_page(self) -> bool {
        matches!(self, Self::Behind | Self::Front)
    }
}

impl AppEvent {
    // Told even when no window is left to show it.
    pub fn ends_a_work(&self) -> bool {
        match self {
            Self::ExportFinished(_) | Self::JoinFinished(_) => true,
            Self::CompressChanged(job) => job.is_finished(),
            _ => false,
        }
    }

    fn trouble(&self) -> Vec<Localized> {
        match self {
            Self::ExportFinished(finished) => finished.clone().trouble(),
            Self::JoinFinished(finished) => finished.trouble().into_iter().collect(),
            Self::CompressChanged(job) => job.trouble(),
            _ => Vec::new(),
        }
    }

    // A video that was not copied is still there, and that page copies it again.
    fn place_to_retry(&self) -> Opens {
        match self {
            Self::CompressChanged(job) if job.was_not_copied() => Opens::Compress,
            _ => Opens::Status,
        }
    }
}

impl Notice {
    pub fn failure(title: String, body: String) -> Self {
        Self {
            title,
            body,
            opens: Opens::Status,
            copy: None,
        }
    }
}

impl AppCore {
    // False when nobody can have seen it.
    pub(crate) fn confirm(
        &self,
        title: &str,
        body: String,
        opens: Opens,
        copies: Vec<PathBuf>,
    ) -> bool {
        if !self.feedback().toast {
            return false;
        }
        let text = |key| i18n::text(self.language(), key);
        self.shell.toast(&Notice {
            title: text(title),
            body,
            opens,
            copy: (!copies.is_empty()).then(|| CopyButton {
                label: text("toast.copy"),
                paths: copies,
            }),
        })
    }

    // The settings only silence confirmations: a clip must not be lost without a word.
    pub(crate) fn tell_failure(&self, title: &str, body: String) {
        self.tell_failure_on(title, body, Opens::Status);
    }

    fn tell_failure_on(&self, title: &str, body: String, opens: Opens) {
        self.shell.play(Sound::Failed);
        self.show(title, body, opens);
    }

    // For what has to be known but is no failure of what was just asked.
    pub(crate) fn tell_quietly(&self, title: &str, body: String) {
        self.show(title, body, Opens::Status);
    }

    fn show(&self, title: &str, body: String, opens: Opens) {
        let title = i18n::text(self.language(), title);
        self.shell.toast(&Notice {
            opens,
            ..Notice::failure(title, body)
        });
    }

    pub(crate) fn tell_trouble(&self, trouble: &Localized, opens: Opens) {
        let title = if trouble.code == CLIP_INCOMPLETE {
            "toast.videoIncomplete"
        } else {
            "toast.actionFailed"
        };
        self.tell_failure_on(title, i18n::render(self.language(), trouble), opens);
    }

    pub fn copy_noticed(&self, paths: &[PathBuf]) {
        if let Err(error) = self.copy_written(paths) {
            tracing::warn!(code = error.code, "copy asked from a notification failed");
            self.tell_without_a_window(&[], &error);
        }
    }

    // The page also shows what it can: a failure must not wait there behind a game.
    pub fn work_moved(&self, event: &AppEvent, sight: Sight) {
        if sight != Sight::Front && !self.is_about_a_replaced_copy(event) {
            for told in event.trouble() {
                self.tell_ended(told, event.place_to_retry());
            }
        }
        match event {
            AppEvent::ExportFinished(finished) if !sight.shows_the_page() => {
                self.export_done(finished);
            }
            AppEvent::JoinFinished(finished) if !sight.shows_the_page() => {
                self.join_done(finished);
            }
            AppEvent::CompressChanged(job) if job.is_finished() => {
                self.compression_done(job, sight.shows_the_page());
            }
            _ => {}
        }
    }

    fn is_about_a_replaced_copy(&self, event: &AppEvent) -> bool {
        matches!(event, AppEvent::CompressChanged(job) if self.discord_copy().has_replaced(job))
    }

    fn export_done(&self, finished: &ExportFinished) {
        if let Some(path) = &finished.path
            && finished.error.is_none()
            && finished.warnings.is_empty()
        {
            self.confirm_file("toast.exportDone", path);
        }
    }

    fn confirm_file(&self, title: &str, path: &str) {
        let opens = Opens::Clip(path.to_owned());
        self.confirm(title, file_name(path).to_owned(), opens, vec![path.into()]);
    }

    // One notification for the whole queue, once nothing is left to compress.
    fn compression_done(&self, job: &CompressJob, in_sight: bool) {
        // It can be pasted now, whatever the queue still has to do.
        let copied = job.is_in_the_clipboard();
        if copied && !in_sight && !self.discord_copy().has_replaced(job) {
            self.say_copied(job);
        }
        let Ok(mut unseen) = self.compressed_unseen.lock() else {
            return;
        };
        if in_sight {
            unseen.clear();
            return;
        }
        if let JobState::Done {
            path,
            bytes,
            warnings,
            ..
        } = &job.state
            && warnings.is_empty()
            && !copied
        {
            unseen.push((path.clone(), *bytes));
        }
        if self.is_compressing() {
            return;
        }
        let done = std::mem::take(&mut *unseen);
        drop(unseen);
        self.say_compressed(&done);
    }

    // Nobody follows this copy any more, and nothing else says that it can be pasted.
    pub fn copy_ready(&self, job: &CompressJob, sight: Sight) {
        if sight.shows_the_page() {
            self.say_copied(job);
        }
    }

    fn say_copied(&self, job: &CompressJob) {
        let JobState::Done { path, bytes, .. } = &job.state else {
            return;
        };
        if job.is_in_the_clipboard() {
            self.say_compressed(&[(path.clone(), *bytes)]);
        }
    }

    // The window is there, on another page or behind the player: nothing on it says that the clip is ready.
    pub fn join_ready(&self, finished: &JoinFinished, sight: Sight) {
        if sight.shows_the_page() {
            self.join_done(finished);
        }
    }

    fn join_done(&self, finished: &JoinFinished) {
        if let Some(path) = &finished.path {
            self.confirm_file("toast.joinDone", path);
        }
    }

    fn say_compressed(&self, done: &[(String, u64)]) {
        let language = self.language();
        let (body, opens) = match done {
            [] => return,
            [(path, size)] => (
                format!("{} · {}", file_name(path), bytes(language, *size, 1)),
                self.opens_result(path),
            ),
            several => (
                i18n::phrase(
                    language,
                    "toast.filesDone",
                    &[("count", several.len().into())],
                ),
                Opens::Compress,
            ),
        };
        let copies = done.iter().map(|(path, _)| path.into()).collect();
        self.confirm("toast.compressDone", body, opens, copies);
    }

    fn opens_result(&self, path: &str) -> Opens {
        let listed = self.with_library(|library| library.contains(Path::new(path)));
        if listed.unwrap_or(false) {
            Opens::Clip(path.to_owned())
        } else {
            Opens::Compress
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compress::Asked;
    use crate::testing::TestApp;

    fn exported(path: Option<&Path>, error: Option<&'static str>) -> AppEvent {
        AppEvent::ExportFinished(ExportFinished {
            id: 1,
            source: r"C:\Clips\Victoire.mp4".into(),
            path: path.map(|path| path.to_string_lossy().into_owned()),
            replaced: false,
            error: error.map(Localized::new),
            warnings: Vec::new(),
        })
    }

    fn done(path: &str) -> JobState {
        JobState::Done {
            path: path.into(),
            bytes: 9_800_000,
            attempts: 1,
            warnings: Vec::new(),
        }
    }

    fn told(app: &TestApp, job: CompressJob, sight: Sight) {
        app.core.work_moved(&AppEvent::CompressChanged(job), sight);
    }

    #[test]
    fn a_failure_is_told_unless_the_page_that_shows_it_is_in_front() {
        for (sight, notices) in [
            (Sight::Closed, 1),
            (Sight::Minimized, 1),
            (Sight::Behind, 1),
            (Sight::Front, 0),
        ] {
            let app = TestApp::new("work-failed");
            app.core
                .work_moved(&exported(None, Some("disk_full")), sight);
            assert_eq!(app.shell.notices().len(), notices, "{sight:?}");
            let error = Localized::new("over_target");
            told(
                &app,
                app.held_job("a.mp4", JobState::Failed { error }),
                sight,
            );
            assert_eq!(app.shell.notices().len(), notices * 2, "{sight:?}");
        }
    }

    #[test]
    fn a_success_is_told_only_when_the_page_cannot_be_seen() {
        for (sight, notices) in [
            (Sight::Closed, 2),
            (Sight::Minimized, 2),
            (Sight::Behind, 0),
            (Sight::Front, 0),
        ] {
            let app = TestApp::new("work-done");
            let path = app.clip("done");
            app.core.work_moved(&exported(Some(&path), None), sight);
            told(&app, app.held_job("a.mp4", done(r"C:\out\a.mp4")), sight);
            assert_eq!(app.shell.notices().len(), notices, "{sight:?}");
        }
    }

    #[test]
    fn only_the_end_of_a_work_is_owed_without_a_window() {
        let app = TestApp::new("work-owed");
        let owed = |state| AppEvent::CompressChanged(app.held_job("ace.mp4", state)).ends_a_work();
        assert!(!owed(JobState::Queued));
        assert!(owed(JobState::Cancelled), "it may end the queue");
        let error = Localized::new("file_missing");
        assert!(owed(JobState::Failed { error }));
        assert!(exported(None, Some("disk_full")).ends_a_work());
        assert!(!AppEvent::HotkeysChanged.ends_a_work());
    }

    #[test]
    fn an_export_that_ends_out_of_sight_opens_and_copies_its_file() {
        let app = TestApp::new("export-out-of-sight");
        let path = app.clip("extract");
        app.core
            .work_moved(&exported(Some(&path), None), Sight::Front);
        assert!(app.shell.notices().is_empty(), "the window says it");
        app.core
            .work_moved(&exported(None, Some("export_cancelled")), Sight::Closed);
        assert!(app.shell.notices().is_empty(), "nothing was written");
        app.core
            .work_moved(&exported(Some(&path), None), Sight::Closed);
        assert_eq!(
            app.shell.notices(),
            [Notice {
                title: "Export terminé".into(),
                body: "app-core-extract.mp4".into(),
                opens: Opens::Clip(path.to_string_lossy().into_owned()),
                copy: Some(CopyButton {
                    label: "Copier".into(),
                    paths: vec![path],
                }),
            }]
        );
    }

    fn joined(path: Option<&Path>, error: Option<&'static str>) -> JoinFinished {
        JoinFinished {
            id: 1,
            sources: vec![r"C:\Clips\a.mp4".into(), r"C:\Clips\b.mp4".into()],
            path: path.map(|path| path.to_string_lossy().into_owned()),
            error: error.map(Localized::new),
        }
    }

    #[test]
    fn a_join_is_told_once_wherever_nobody_can_see_that_it_ended() {
        for (sight, elsewhere, told) in [
            (Sight::Closed, false, 1),
            (Sight::Minimized, true, 1),
            (Sight::Behind, true, 1),
            (Sight::Front, true, 1),
            (Sight::Front, false, 0),
        ] {
            let app = TestApp::new("join-told");
            let path = app.clip("joined");
            let finished = joined(Some(&path), None);
            app.core
                .work_moved(&AppEvent::JoinFinished(finished.clone()), sight);
            if elsewhere {
                app.core.join_ready(&finished, sight);
            }
            let notices = app.shell.notices();
            assert_eq!(notices.len(), told, "{sight:?}");
            for notice in notices {
                assert_eq!(notice.body, "app-core-joined.mp4");
                assert_eq!(notice.opens, Opens::Clip(path.to_string_lossy().into()));
            }
        }
    }

    #[test]
    fn a_join_that_fails_is_told_without_a_window_and_a_cancelled_one_never() {
        for (sight, error, told) in [
            (Sight::Closed, "disk_full", 1),
            (Sight::Behind, "disk_full", 1),
            (Sight::Front, "disk_full", 0),
            (Sight::Closed, "export_cancelled", 0),
        ] {
            let app = TestApp::new("join-failed-told");
            let finished = joined(None, Some(error));
            let ended = AppEvent::JoinFinished(finished.clone());
            app.core.work_moved(&ended, sight);
            app.core.join_ready(&finished, sight);
            assert_eq!(app.shell.toasts().len(), told, "{sight:?} {error}");
        }
    }

    #[test]
    fn a_queue_that_ends_out_of_sight_is_told_once_with_every_file() {
        let app = TestApp::new("queue-out-of-sight");
        let first = app.held_job("a.mp4", JobState::Queued);
        let second = app.held_job("b.mp4", JobState::Queued);
        told(
            &app,
            app.move_job(first.id, done(r"C:\out\a.mp4")),
            Sight::Closed,
        );
        assert!(app.shell.notices().is_empty(), "one is still to come");
        told(
            &app,
            app.move_job(second.id, done(r"C:\out\b.mp4")),
            Sight::Closed,
        );
        let [notice] = &app.shell.notices()[..] else {
            panic!("{:?}", app.shell.notices());
        };
        assert_eq!(notice.title, "Compression terminée");
        assert_eq!(notice.body, "2 vidéos");
        assert_eq!(notice.opens, Opens::Compress);
        assert_eq!(notice.copy.as_ref().map(|copy| copy.paths.len()), Some(2));
    }

    #[test]
    fn a_queue_that_ends_badly_still_tells_the_files_that_are_done() {
        let failed = JobState::Failed {
            error: Localized::new("over_target"),
        };
        for last in [JobState::Cancelled, failed] {
            let app = TestApp::new("queue-ends-badly");
            let next = app.held_job("b.mp4", JobState::Queued);
            told(
                &app,
                app.held_job("a.mp4", done(r"C:\out\a.mp4")),
                Sight::Closed,
            );
            told(&app, app.move_job(next.id, last), Sight::Closed);
            let mut notices = app.shell.notices();
            notices.retain(|notice| notice.title == "Compression terminée");
            let [notice] = &notices[..] else {
                panic!("one notification for all: {notices:?}");
            };
            assert!(notice.body.starts_with("a.mp4"), "{}", notice.body);
        }
    }

    #[test]
    fn a_compressed_video_is_named_with_its_size_and_opens_in_the_player_when_listed() {
        let app = TestApp::new("one-out-of-sight");
        app.core.open_library().expect("library");
        let clip = app.clip("small").to_string_lossy().into_owned();
        app.core
            .index_changes(&[clip.clone().into()])
            .expect("index");
        for (path, opens) in [
            (clip.as_str(), Opens::Clip(clip.clone())),
            (r"C:\out\elsewhere.mp4", Opens::Compress),
        ] {
            told(&app, app.held_job("a.mp4", done(path)), Sight::Closed);
            let notice = app.shell.notices().pop().expect("told");
            assert_eq!(notice.opens, opens);
            assert!(notice.body.starts_with(file_name(path)), "{}", notice.body);
            assert!(notice.body.contains("Mo"), "{}", notice.body);
        }
    }

    #[test]
    fn what_was_compressed_in_sight_is_not_told_later() {
        let app = TestApp::new("queue-seen");
        let next = app.held_job("b.mp4", JobState::Queued);
        told(
            &app,
            app.held_job("a.mp4", done(r"C:\out\a.mp4")),
            Sight::Closed,
        );
        told(
            &app,
            app.move_job(next.id, done(r"C:\out\b.mp4")),
            Sight::Front,
        );
        told(
            &app,
            app.held_job("c.mp4", JobState::Cancelled),
            Sight::Closed,
        );
        assert!(app.shell.notices().is_empty());
    }

    #[test]
    fn a_copy_that_nobody_follows_is_told_when_the_page_shows_something_else() {
        let app = TestApp::new("copy-ready");
        let job = |copies| CompressJob {
            asked: Some(Asked { ticket: 1, copies }),
            ..app.held_job("a.mp4", done(r"C:\out\a.mp4"))
        };
        app.core.copy_ready(&job(false), Sight::Front);
        app.core.copy_ready(&job(true), Sight::Minimized);
        assert!(app.shell.notices().is_empty(), "said elsewhere");
        app.core.copy_ready(&job(true), Sight::Front);
        assert_eq!(app.shell.notices().len(), 1);
    }

    #[test]
    fn a_copy_is_told_at_once_and_the_rest_of_the_queue_at_its_end() {
        let app = TestApp::new("copy-before-the-queue");
        let next = app.held_job("b.mp4", JobState::Queued);
        let copy = app.held_copy("a.mp4", done(r"C:\out\a.mp4"));
        told(&app, copy, Sight::Minimized);
        let bodies = || {
            let notices = app.shell.notices().into_iter();
            notices.map(|notice| notice.body).collect::<Vec<_>>()
        };
        assert!(matches!(&bodies()[..], [copy] if copy.starts_with("a.mp4")));
        let last = app.move_job(next.id, done(r"C:\out\b.mp4"));
        told(&app, last, Sight::Minimized);
        assert!(matches!(&bodies()[..], [_, queue] if queue.starts_with("b.mp4")));
    }

    #[test]
    fn a_copy_with_some_sound_missing_is_still_told_as_copied() {
        let app = TestApp::new("copy-warned");
        let state = JobState::Done {
            path: r"C:\out\a.mp4".into(),
            bytes: 9_800_000,
            attempts: 1,
            warnings: vec![Localized::new("compress_sound_late")],
        };
        told(&app, app.held_copy("a.mp4", state), Sight::Minimized);
        let notices = app.shell.notices().into_iter();
        let titles: Vec<_> = notices.map(|notice| notice.title).collect();
        assert_eq!(titles.len(), 2, "{titles:?}");
        assert!(titles.contains(&"Compression terminée".to_owned()));
        let job = app.core.compress_jobs().pop().expect("job");
        app.core.copy_ready(&job, Sight::Front);
        let last = app.shell.notices().split_off(2);
        assert!(matches!(&last[..], [told] if told.title == "Compression terminée"));
    }

    #[test]
    fn the_end_of_a_work_stays_quiet_with_confirmations_turned_off() {
        let app = TestApp::new("work-quiet");
        app.core
            .update(|settings| settings.feedback.toast = false)
            .expect("settings");
        let path = app.clip("quiet");
        app.core
            .work_moved(&exported(Some(&path), None), Sight::Closed);
        told(
            &app,
            app.held_job("a.mp4", done(r"C:\out\a.mp4")),
            Sight::Closed,
        );
        assert!(app.shell.notices().is_empty());
    }

    #[test]
    fn a_file_gone_since_its_notification_is_not_copied() {
        let app = TestApp::new("copy-noticed");
        let clip = app.clip("copied");
        app.core.copy_noticed(std::slice::from_ref(&clip));
        assert_eq!(app.shell.copied(), [vec![clip.clone()]]);
        assert!(app.shell.notices().is_empty());
        std::fs::remove_file(&clip).expect("remove");
        app.core.copy_noticed(&[clip]);
        assert_eq!(app.shell.copied().len(), 1);
        assert_eq!(app.shell.toasts()[0].0, "Action impossible");
    }
}

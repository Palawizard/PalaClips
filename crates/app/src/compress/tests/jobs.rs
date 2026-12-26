use super::*;

const PATH: &str = "C:\\Videos\\ace.mp4";

fn running(attempt: u32, fraction: f64) -> JobState {
    JobState::Running { attempt, fraction }
}

fn done(warnings: Vec<Localized>) -> JobState {
    JobState::Done {
        path: "C:\\Videos\\ace (compressé).mp4".into(),
        bytes: 9_500_000,
        attempts: 1,
        warnings,
    }
}

impl Opened {
    fn moves(&self, app: &TestApp, id: u32, state: JobState) -> JobRow {
        let job = app.move_job(id, state);
        self.page.receive(AppEvent::CompressChanged(job));
        self.settle();
        self.jobs().remove(0)
    }

    fn buttons(&self) -> Vec<String> {
        let row = self.item(AccessibleRole::ListItem, "ace.mp4");
        let inside = read_below(&row).into_iter();
        let buttons = inside.filter(|item| item.accessible_role() == AccessibleRole::Button);
        buttons.map(|item| label(&item)).collect()
    }
}

#[test]
fn a_job_shows_where_it_is_and_what_can_be_done_with_it() {
    let app = TestApp::new("compress-stages");
    let id = app.held_job(PATH, JobState::Queued).id;
    let opened = Opened::at(&app, Place::Compress);
    assert_eq!(opened.jobs()[0].stage, JobStage::Waiting);
    assert_eq!(opened.buttons(), ["Annuler"]);
    let row = opened.moves(&app, id, running(1, 0.25));
    assert_eq!((row.stage, row.done), (JobStage::Running, 0.25));
    assert!(row.percent.contains("25") && row.attempt.is_empty());
    assert_eq!(opened.buttons(), ["Annuler"]);
    let said = row.label;
    let row = opened.moves(&app, id, running(2, 0.5));
    assert!(row.attempt.contains('2') && row.said.contains("50"));
    assert_eq!(row.label, said, "its progress is read on its own");
    assert!(!opened.queue().get_clearable());
    let late = Localized::new("compress_starts_late").with("seconds", 0.5);
    let row = opened.moves(&app, id, done(vec![late]));
    assert_eq!((row.stage, row.attempt.as_str()), (JobStage::Done, ""));
    assert!(row.size.contains("9") && !row.message.is_empty());
    assert_eq!(
        opened.buttons(),
        ["Copier", "Ouvrir l'emplacement", "Retirer ace.mp4"]
    );
    assert!(opened.queue().get_clearable());
    let failed = JobState::Failed {
        error: Localized::new("internal_error"),
    };
    let row = opened.moves(&app, id, failed);
    assert!(row.stage == JobStage::Failed && !row.message.is_empty());
    assert_eq!(opened.buttons(), ["Réessayer", "Retirer ace.mp4"]);
    let row = opened.moves(&app, id, JobState::Cancelled);
    assert!(row.stage == JobStage::Cancelled && row.message.is_empty());
    assert_eq!(opened.buttons(), ["Réessayer", "Retirer ace.mp4"]);
}

#[test]
fn a_job_is_cancelled_tried_again_and_removed_from_its_row() {
    let app = TestApp::new("compress-job-buttons");
    app.held_job(PATH, JobState::Queued);
    let opened = Opened::at(&app, Place::Compress);
    let follow = || {
        opened.work_done();
        let jobs = app.core.compress_jobs().into_iter();
        jobs.for_each(|job| opened.page.receive(AppEvent::CompressChanged(job)));
        opened.settle();
        opened.jobs()[0].stage
    };
    opened.click_on(AccessibleRole::Button, "Annuler");
    assert_eq!(follow(), JobStage::Cancelled);
    opened.assert_focus(AccessibleRole::Button, "Réessayer");
    opened.press(Key::Return);
    assert_eq!(follow(), JobStage::Waiting);
    opened.press(Key::Return);
    assert_eq!(follow(), JobStage::Cancelled);
    opened.click_on(AccessibleRole::Button, "Retirer ace.mp4");
    assert!(opened.jobs().is_empty());
    opened.assert_focus(AccessibleRole::Button, "Choisir des clips");
}

#[test]
fn the_finished_jobs_leave_together() {
    let app = TestApp::new("compress-clear");
    app.held_job(PATH, done(Vec::new()));
    app.held_job("C:\\Videos\\next.mp4", JobState::Queued);
    app.held_job("C:\\Videos\\old.mp4", JobState::Cancelled);
    let opened = Opened::at(&app, Place::Compress);
    assert_eq!(opened.jobs().len(), 3);
    opened.click_on(AccessibleRole::Button, "Effacer les terminés");
    let left: Vec<_> = opened.jobs().iter().map(|row| row.name.clone()).collect();
    assert_eq!(left, ["next.mp4"]);
    opened.assert_focus(AccessibleRole::Text, "File d'attente");
}

#[test]
fn a_file_that_is_gone_says_so_when_it_is_asked_for() {
    let app = TestApp::new("compress-lost");
    let id = app.held_job(PATH, done(Vec::new())).id;
    let opened = Opened::at(&app, Place::Compress);
    app.core.compress_remove(id);
    opened.click_on(AccessibleRole::Button, "Copier");
    opened.work_done();
    assert!(!opened.queue().get_copied());
    assert_ne!(opened.queue().get_error(), "");
}

#[test]
fn a_copy_that_the_clipboard_refused_does_not_say_it_was_copied() {
    let app = TestApp::new("compress-copy-refused");
    let id = app.held_copy(PATH, JobState::Queued).id;
    let opened = Opened::at(&app, Place::Compress);
    let refused = Localized::new("clipboard_failed").with("detail", "busy");
    for (warnings, copied) in [(vec![refused], false), (Vec::new(), true)] {
        let row = opened.moves(&app, id, done(warnings));
        assert_eq!((row.handed_over, row.is_a_copy), (copied, true));
        assert_eq!(opened.buttons(), ["Copier", "Retirer ace.mp4"]);
    }
}

#[test]
fn another_window_finds_the_jobs_again() {
    let app = TestApp::new("compress-reopened");
    app.held_job(PATH, running(1, 0.5));
    let mut opened = Opened::at(&app, Place::Compress);
    opened.drop_file(&app.video_clip("ace"));
    app.core
        .update(|settings| settings.language = LanguageSetting::En)
        .expect("language");
    opened.reopen(&app, Place::Compress);
    assert_eq!((opened.drafts().len(), opened.jobs().len()), (0, 1));
    assert_eq!(opened.buttons(), ["Cancel"]);
}

#[test]
fn every_language_fits_in_the_smallest_window() {
    let app = TestApp::new("compress-languages");
    let id = app.held_job(PATH, JobState::Queued).id;
    let opened = Opened::at(&app, Place::Compress);
    opened.resize(900, 600);
    opened.add_half(&app.video_clip("ace"));
    let failed = JobState::Failed {
        error: Localized::new("internal_error"),
    };
    for state in [running(2, 0.5), done(Vec::new()), failed] {
        opened.moves(&app, id, state);
        opened.assert_every_language_fits(&app);
    }
}

use super::*;
use crate::notice::{Opens, Sight};
use crate::testing::TestApp;
use palaclips_engine::library::Losses;

fn fill(app: &TestApp, states: Vec<JobState>) {
    for state in states {
        app.held_job("missing.mp4", state);
    }
}

fn states(app: &TestApp) -> Vec<(u32, &'static str)> {
    app.core
        .compress_jobs()
        .iter()
        .map(|job| (job.id, name_of(&job.state)))
        .collect()
}

fn name_of(state: &JobState) -> &'static str {
    match state {
        JobState::Queued => "queued",
        JobState::Running { .. } => "running",
        JobState::Done { .. } => "done",
        JobState::Failed { .. } => "failed",
        JobState::Cancelled => "cancelled",
    }
}

fn done(app: &TestApp) -> JobState {
    JobState::Done {
        path: app.dir.join("done.mp4").to_string_lossy().into_owned(),
        bytes: 9_000_000,
        attempts: 1,
        warnings: Vec::new(),
    }
}

#[test]
fn a_video_is_known_by_its_extension() {
    let known = |name: &str| is_video(Path::new(name));
    assert!(known("C:\\Videos\\ace.mp4") && known("ace.old.MKV"));
    assert!(!known("notes.txt") && !known("mp4") && !known("C:\\Videos.mp4\\ace"));
}

#[test]
fn a_compression_ends_done_with_its_losses_cancelled_or_failed() {
    let written = CompressResult {
        path: "C:\\Clips\\small.mp4".into(),
        bytes: 9_000_000,
        attempts: 1,
        plan: input(Path::new("a.mp4")).plan,
        losses: Losses {
            late_tracks: vec![1],
            ..Losses::default()
        },
    };
    let JobState::Done { warnings, .. } = ended(Ok(written)) else {
        panic!("done");
    };
    assert_eq!(warnings[0].code, "compress_sound_late");
    let stopped = EngineError::CompressCancelled.localized();
    assert!(matches!(ended(Err(stopped)), JobState::Cancelled));
    let JobState::Failed { error } = ended(Err(internal_error())) else {
        panic!("failed");
    };
    assert_eq!(error.code, "internal_error");
}

fn failed() -> JobState {
    JobState::Failed {
        error: Localized::new("internal_error"),
    }
}

fn input(path: &Path) -> CompressInput {
    CompressInput {
        source: PlanInput {
            path: path.to_string_lossy().into_owned(),
            target_bytes: 10_000_000,
            codec: CompressCodec::H264,
            all_tracks: false,
            audio: None,
            start_secs: 0.0,
            end_secs: None,
        },
        plan: CompressPlan {
            width: 64,
            height: 64,
            fps: 10,
            video_kbps: 100,
            audio_kbps: 0,
            audio_tracks: 0,
            copy_bytes: None,
        },
        asked: None,
    }
}

#[test]
fn an_added_file_is_compressed_without_any_other_action() {
    let app = TestApp::new("compress-worker");
    *app.core.encoders_cache() = Some(Vec::new());
    let video = app.video_clip("source");
    app.core.open_library().expect("library");
    app.shell.clear();
    let mut input = input(&video);
    input.plan.copy_bytes = Some(1_137);
    app.core.compress_add(vec![input]).expect("added");
    app.shell.wait_for(|event| {
        matches!(event, AppEvent::CompressChanged(job)
            if matches!(job.state, JobState::Done { .. } | JobState::Failed { .. }))
    });
    let mut seen: Vec<&str> = app
        .shell
        .events()
        .iter()
        .filter_map(|event| match event {
            AppEvent::CompressChanged(job) => Some(name_of(&job.state)),
            _ => None,
        })
        .collect();
    seen.dedup();
    assert_eq!(seen, ["queued", "running", "done"]);
    assert!(app.core.finished_output(1).expect("output").is_file());
}

#[test]
fn two_parts_of_one_clip_and_a_new_try_each_write_their_own_file() {
    let app = TestApp::new("compress-names");
    *app.core.encoders_cache() = Some(Vec::new());
    app.core.compress.lock().expect("queue").worker = true;
    let video = app.video_clip("source");
    app.core.open_library().expect("library");
    let mut input = input(&video);
    input.plan.copy_bytes = Some(1_137);
    let batch = vec![input.clone(), input.clone(), input];
    app.core.compress_add(batch).expect("added");
    app.core.compress_cancel(1);
    run_queue(&app.core, AppCore::encoders);
    assert_eq!(states(&app), [(1, "cancelled"), (2, "done"), (3, "done")]);
    app.core.compress.lock().expect("queue").worker = true;
    app.core.compress_retry(1).expect("retry");
    run_queue(&app.core, AppCore::encoders);
    let mut names = [1, 2, 3].map(|id| app.core.finished_output(id).expect("output"));
    assert!(names.iter().all(|name| name.is_file()));
    names.sort();
    let expected = ["source_10MB.mp4", "source_10MB_2.mp4", "source_10MB_3.mp4"];
    assert_eq!(names, expected.map(|name| video.with_file_name(name)));
}

#[test]
fn a_batch_with_an_unreadable_file_adds_nothing() {
    let app = TestApp::new("compress-batch");
    app.core.compress.lock().expect("queue").worker = true;
    let video = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/blank.mp4");
    let batch = vec![input(&video), input(&app.dir.join("deleted.mp4"))];
    let refused = app.core.compress_add(batch).expect_err("refused");
    assert_eq!(refused.code, "compress_file_refused");
    assert_eq!(refused.params["name"], "deleted.mp4");
    assert_eq!(refused.params["reason"]["code"], "file_missing");
    assert_eq!(states(&app), []);
    app.core.compress_add(vec![input(&video)]).expect("added");
    assert_eq!(states(&app), [(1, "queued")]);
}

#[test]
fn queued_files_run_in_order_and_the_worker_stops_after_the_last() {
    let app = TestApp::new("compress-order");
    fill(&app, vec![JobState::Queued, JobState::Queued]);
    for expected in 1..=2 {
        let (id, _, _) = app.core.next_request().expect("request");
        assert_eq!(id, expected);
        app.core.update_job(id, JobState::Cancelled);
    }
    assert!(app.core.next_request().is_none());
    assert!(!app.core.compress.lock().expect("queue").worker);
}

#[test]
fn cancelling_a_queued_file_skips_it() {
    let app = TestApp::new("compress-cancel-queued");
    fill(&app, vec![JobState::Queued, JobState::Queued]);
    app.core.compress_cancel(1);
    assert_eq!(states(&app), [(1, "cancelled"), (2, "queued")]);
    assert_eq!(app.core.next_request().expect("request").0, 2);
}

#[test]
fn cancelling_the_running_file_asks_its_compression_to_stop() {
    let app = TestApp::new("compress-cancel-running");
    fill(&app, vec![JobState::Queued]);
    let (id, _, cancel) = app.core.next_request().expect("request");
    app.core.compress_cancel(99);
    assert!(!cancel.load(Ordering::Relaxed));
    app.core.compress_cancel(id);
    assert!(cancel.load(Ordering::Relaxed));
}

#[test]
fn clearing_keeps_the_files_still_to_do() {
    let app = TestApp::new("compress-clear");
    let running = JobState::Running {
        attempt: 1,
        fraction: 0.5,
    };
    fill(
        &app,
        vec![
            done(&app),
            running,
            failed(),
            JobState::Queued,
            JobState::Cancelled,
        ],
    );
    app.core.compress_remove(2);
    app.core.compress_remove(3);
    assert_eq!(states(&app).len(), 4);
    app.core.compress_clear();
    assert_eq!(states(&app), [(2, "running"), (4, "queued")]);
    assert_eq!(
        app.core.compress_retry(1).expect_err("forgotten").code,
        "clip_unknown"
    );
}

#[test]
fn only_a_failed_or_cancelled_file_can_be_tried_again() {
    let app = TestApp::new("compress-retry");
    fill(&app, vec![failed(), JobState::Cancelled, done(&app)]);
    for id in 1..=3 {
        app.core.compress_retry(id).expect("retry");
    }
    assert_eq!(states(&app), [(1, "queued"), (2, "queued"), (3, "done")]);
}

#[test]
fn a_source_is_read_with_its_thumbnail_and_only_the_chosen_length_is_planned() {
    let app = TestApp::new("compress-probe");
    let clip = app.video_clip("source");
    let view = app
        .core
        .compress_probe(&clip.to_string_lossy())
        .expect("probe");
    let thumbnail = PathBuf::from(view.thumbnail.expect("thumbnail"));
    assert!(thumbnail.starts_with(&*app.dir) && thumbnail.exists());

    let source = SourceInfo {
        duration_secs: 10.0,
        ..view.source
    };
    let mut wanted = input(&clip).source;
    for (start_secs, end_secs, expected) in [
        (0.0, None, 10.0),
        (2.0, Some(5.0), 3.0),
        (2.0, Some(99.0), 8.0),
        (-4.0, Some(5.0), 5.0),
        (6.0, Some(5.0), 0.0),
        (0.0, Some(-1.0), 0.0),
        (0.0, Some(f64::NAN), 10.0),
    ] {
        wanted.start_secs = start_secs;
        wanted.end_secs = end_secs;
        assert_eq!(duration_of(&source, &wanted), expected);
    }
}

#[test]
fn the_chosen_part_and_sound_reach_the_plan_and_the_queue() {
    let app = TestApp::new("compress-request");
    app.core.compress.lock().expect("queue").worker = true;
    let clip = app.video_clip("source");
    let whole = input(&clip);
    let length = app
        .core
        .compress_plan(&whole.source)
        .expect("plan")
        .duration_secs;
    let mut part = whole.clone();
    part.source.start_secs = length / 4.0;
    part.source.end_secs = Some(length / 2.0);
    part.source.codec = CompressCodec::Av1;
    part.source.all_tracks = true;
    part.source.audio = Some(AudioSelection {
        tracks: vec![0],
        gains: vec![0.5],
    });
    let planned = app.core.compress_plan(&part.source).expect("plan");
    assert!((planned.duration_secs - length / 4.0).abs() < 1e-9);

    app.core.compress_add(vec![part.clone()]).expect("added");
    let (_, queued, _) = app.core.next_request().expect("request");
    let request = app.core.request_of(queued).expect("request");
    assert_eq!(request.source, clip);
    assert_eq!(request.start_secs, part.source.start_secs);
    assert_eq!(request.end_secs, part.source.end_secs);
    assert_eq!(request.target_bytes, part.source.target_bytes);
    assert_eq!(request.codec, part.source.codec);
    assert!(request.all_tracks);
    assert_eq!(request.audio, part.source.audio);
    assert_eq!(request.plan, part.plan);
}

#[test]
fn trying_again_starts_the_worker() {
    let app = TestApp::new("compress-retry-worker");
    *app.core.encoders_cache() = Some(Vec::new());
    fill(&app, vec![JobState::Cancelled]);
    app.core.compress.lock().expect("queue").worker = false;
    app.core.compress_retry(1).expect("retry");
    app.shell.wait_for(|event| {
        matches!(event, AppEvent::CompressChanged(job) if matches!(job.state, JobState::Failed { .. }))
    });
}

#[test]
fn a_file_that_cannot_be_read_ends_as_failed_and_frees_the_worker() {
    let app = TestApp::new("compress-missing");
    *app.core.encoders_cache() = Some(Vec::new());
    fill(&app, vec![JobState::Queued]);
    run_queue(&app.core, AppCore::encoders);
    assert_eq!(states(&app), [(1, "failed")]);
    assert!(!app.core.compress.lock().expect("queue").worker);
}

#[test]
fn every_waiting_file_fails_with_the_cause_when_the_encoders_cannot_be_read() {
    let app = TestApp::new("compress-no-encoders");
    fill(&app, vec![JobState::Queued, JobState::Queued]);
    run_queue(&app.core, |_| Err(Localized::new("no_video_encoder")));
    assert_eq!(states(&app), [(1, "failed"), (2, "failed")]);
    for job in app.core.compress_jobs() {
        assert!(
            matches!(&job.state, JobState::Failed { error } if error.code == "no_video_encoder")
        );
    }
    assert!(!app.core.compress.lock().expect("queue").worker);
}

#[test]
fn only_a_finished_file_can_be_copied_or_shown() {
    let app = TestApp::new("compress-output");
    fill(&app, vec![done(&app), JobState::Queued]);
    assert_eq!(
        app.core.finished_output(1).expect("output"),
        app.dir.join("done.mp4")
    );
    assert!(app.core.finished_output(2).is_err());
}

#[test]
fn a_copy_is_named_after_its_clip_outside_of_the_clips() {
    let app = TestApp::new("compress-copy-name");
    let clip = app.video_clip("ace");
    let asked = |copies| {
        let asked = Asked { ticket: 1, copies };
        CompressInput {
            asked: Some(asked),
            ..input(&clip)
        }
    };
    let output = |copies| app.core.request_of(asked(copies)).expect("request").output;
    assert_eq!(output(false), clip.with_file_name("ace_10MB.mp4"));
    assert_eq!(output(true), app.dir.join("copies").join("ace_10MB.mp4"));
}

#[test]
fn a_copy_that_the_clipboard_refuses_is_kept_and_can_be_copied_again() {
    let app = TestApp::new("compress-copy-refused");
    *app.core.encoders_cache() = Some(Vec::new());
    app.core.compress.lock().expect("queue").worker = true;
    app.core.open_library().expect("library");
    app.stop_watching();
    let mut input = input(&app.video_clip("ace"));
    input.plan.copy_bytes = Some(1_137);
    input.asked = Some(Asked {
        ticket: 1,
        copies: true,
    });
    app.core.compress_add(vec![input]).expect("added");
    app.shell.refuse_copies(true);
    app.shell.clear();
    run_queue(&app.core, AppCore::encoders);
    let told = || app.core.compress_jobs()[0].trouble();
    assert_eq!(states(&app), [(1, "done")]);
    assert_eq!(told()[0].code, "clip_failed", "not an incomplete video");
    let said = crate::i18n::render(crate::i18n::Language::Fr, &told()[0]);
    assert!(said.contains("dans Compression"), "{said}");
    let ended = AppEvent::CompressChanged(app.core.compress_jobs().remove(0));
    app.core.work_moved(&ended, Sight::Closed);
    assert_eq!(app.shell.notices()[0].opens, Opens::Compress);
    let copy = app.core.finished_output(1).expect("output");
    assert!(copy.is_file() && copy.starts_with(app.dir.join("copies")));
    let code = |answer: Result<(), Localized>| answer.err().map(|error| error.code);
    assert_eq!(code(app.core.compress_copy(1)), Some("clipboard_failed"));
    app.shell.refuse_copies(false);
    assert_eq!(code(app.core.compress_copy(1)), None);
    assert_eq!(app.shell.copied(), [vec![copy.clone()]]);
    assert!(told().is_empty(), "it is in the clipboard now");
    std::fs::remove_file(&copy).expect("remove");
    assert_eq!(code(app.core.compress_copy(1)), Some("file_missing"));
    assert_eq!(app.shell.copied().len(), 1);
    let added = |event: &AppEvent| matches!(event, AppEvent::LibraryChanged { .. });
    assert!(!app.shell.events().iter().any(added));
}

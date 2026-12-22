use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_engine::EngineError;
use palaclips_engine::encode::EncoderInfo;
use palaclips_engine::events::Localized;
use palaclips_engine::library::{
    AudioSelection, CompressCodec, CompressPlan, CompressProgress, CompressRequest, CompressResult,
    Quality, SourceInfo, compress, compressed_name, plan_compression, probe_source,
    thumbnail_from_file,
};
use palaclips_engine::paths::thumbnail_in;
use serde::{Deserialize, Serialize};

use crate::actions::{about_clips, incomplete_clip};
use crate::rendering::{Told, guarded, told};
use crate::shell::AppEvent;
use crate::{AppCore, explorer, internal_error};

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "mov", "webm", "avi", "m4v", "wmv", "flv", "ts",
];
const PROGRESS_STEP: f64 = 0.01;
pub(crate) const TOLD: Told = Told {
    starts_late: "compress_starts_late",
    shorter: "compress_shorter",
    sound_late: "compress_sound_late",
};

pub fn is_video(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|extension| {
        let mut known = VIDEO_EXTENSIONS.iter();
        known.any(|known| known.eq_ignore_ascii_case(extension))
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running {
        attempt: u32,
        fraction: f64,
    },
    Done {
        path: String,
        bytes: u64,
        attempts: u32,
        warnings: Vec<Localized>,
    },
    Failed {
        error: Localized,
    },
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompressJob {
    pub id: u32,
    pub source: String,
    pub target_bytes: u64,
    pub codec: CompressCodec,
    pub plan: CompressPlan,
    #[serde(flatten)]
    pub state: JobState,
}

impl CompressJob {
    // What someone has to read when the queue is not there to show it.
    pub fn trouble(&self) -> Vec<Localized> {
        match &self.state {
            JobState::Failed { error } => {
                vec![about_clips(std::slice::from_ref(&self.source), error)]
            }
            JobState::Done { warnings, .. } => {
                let warnings = warnings.iter();
                warnings
                    .map(|warning| incomplete_clip(&self.source, warning))
                    .collect()
            }
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlanInput {
    pub path: String,
    pub target_bytes: u64,
    pub codec: CompressCodec,
    pub all_tracks: bool,
    #[serde(default)]
    pub audio: Option<AudioSelection>,
    #[serde(default)]
    pub start_secs: f64,
    #[serde(default)]
    pub end_secs: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CompressInput {
    #[serde(flatten)]
    pub source: PlanInput,
    pub plan: CompressPlan,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProbeView {
    pub source: SourceInfo,
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanView {
    pub plan: CompressPlan,
    pub quality: Quality,
    pub estimated_bytes: u64,
    pub duration_secs: f64,
}

#[derive(Debug, Default)]
pub struct CompressQueue {
    pub(crate) jobs: Vec<CompressJob>,
    pub(crate) requests: HashMap<u32, CompressInput>,
    running: Option<(u32, Arc<AtomicBool>)>,
    pub(crate) worker: bool,
    pub(crate) next: u32,
}

fn duration_of(source: &SourceInfo, input: &PlanInput) -> f64 {
    let (start, end) = source.part(input.start_secs, input.end_secs);
    end - start
}

pub fn preview(plan: CompressPlan, codec: CompressCodec, duration_secs: f64) -> PlanView {
    PlanView {
        quality: plan.quality(codec),
        estimated_bytes: plan.estimated_bytes(duration_secs),
        plan,
        duration_secs,
    }
}

// The name is chosen as the file starts: two parts of one clip, or a new try, would otherwise
// replace what another file of the queue has written since.
fn request_of(input: CompressInput) -> CompressRequest {
    let CompressInput {
        source: asked,
        plan,
    } = input;
    let source = PathBuf::from(asked.path);
    CompressRequest {
        output: compressed_name(&source, asked.target_bytes),
        source,
        target_bytes: asked.target_bytes,
        codec: asked.codec,
        all_tracks: asked.all_tracks,
        audio: asked.audio,
        start_secs: asked.start_secs,
        end_secs: asked.end_secs,
        plan,
    }
}

impl AppCore {
    fn source_info(&self, path: &Path) -> Result<SourceInfo, Localized> {
        probe_source(path).map_err(|error| match error {
            EngineError::FileMissing => self.missing(path),
            error => error.localized(),
        })
    }

    pub fn compress_probe(&self, path: &str) -> Result<ProbeView, Localized> {
        let path = PathBuf::from(path);
        let source = self.source_info(&path)?;
        let thumbnail = self
            .paths
            .thumbnails()
            .ok()
            .map(|dir| thumbnail_in(&dir, &path))
            .filter(|thumbnail| thumbnail.exists() || thumbnail_from_file(&path, thumbnail).is_ok())
            .map(|thumbnail| thumbnail.to_string_lossy().into_owned());
        Ok(ProbeView { source, thumbnail })
    }

    pub fn compress_plan(&self, input: &PlanInput) -> Result<PlanView, Localized> {
        let source = self.source_info(Path::new(&input.path))?;
        let duration_secs = duration_of(&source, input);
        let plan = plan_compression(
            &source,
            input.target_bytes,
            input.codec,
            input.all_tracks,
            input.audio.as_ref(),
            duration_secs,
        )?;
        Ok(preview(plan, input.codec, duration_secs))
    }

    pub fn compress_jobs(&self) -> Vec<CompressJob> {
        self.compress
            .lock()
            .map(|queue| queue.jobs.clone())
            .unwrap_or_default()
    }

    pub fn compress_add(
        self: &Arc<Self>,
        inputs: Vec<CompressInput>,
    ) -> Result<Vec<CompressJob>, Localized> {
        for input in &inputs {
            let path = Path::new(&input.source.path);
            self.source_info(path).map_err(|reason| {
                let name = path.file_name().unwrap_or(path.as_os_str());
                Localized::new("compress_file_refused")
                    .with("name", name.to_string_lossy())
                    .with("reason", reason)
            })?;
        }
        let mut queue = self.compress.lock().map_err(|_| internal_error())?;
        if !inputs.is_empty() {
            self.ensure_worker(&mut queue)?;
        }
        let mut added = Vec::new();
        for input in inputs {
            queue.next += 1;
            let id = queue.next;
            let job = CompressJob {
                id,
                source: input.source.path.clone(),
                target_bytes: input.source.target_bytes,
                codec: input.source.codec,
                plan: input.plan.clone(),
                state: JobState::Queued,
            };
            queue.requests.insert(id, input);
            queue.jobs.push(job.clone());
            added.push(job);
        }
        for job in &added {
            self.emit_job(job);
        }
        Ok(added)
    }

    pub fn compress_cancel(&self, id: u32) {
        let Ok(mut queue) = self.compress.lock() else {
            return;
        };
        if let Some((running, cancel)) = &queue.running
            && *running == id
        {
            cancel.store(true, Ordering::Relaxed);
            return;
        }
        if let Some(job) = queue
            .jobs
            .iter_mut()
            .find(|job| job.id == id && matches!(job.state, JobState::Queued))
        {
            job.state = JobState::Cancelled;
            self.emit_job(job);
        }
    }

    pub(crate) fn cancel_every_compression(&self) {
        for job in self.compress_jobs() {
            self.compress_cancel(job.id);
        }
    }

    pub fn compress_clear(&self) {
        if let Ok(mut queue) = self.compress.lock() {
            let CompressQueue { jobs, requests, .. } = &mut *queue;
            jobs.retain(|job| {
                let keep = matches!(job.state, JobState::Queued | JobState::Running { .. });
                if !keep {
                    requests.remove(&job.id);
                }
                keep
            });
        }
    }

    pub fn compress_remove(&self, id: u32) {
        if let Ok(mut queue) = self.compress.lock() {
            let finished = queue.jobs.iter().any(|job| {
                job.id == id && !matches!(job.state, JobState::Queued | JobState::Running { .. })
            });
            if finished {
                queue.jobs.retain(|job| job.id != id);
                queue.requests.remove(&id);
            }
        }
    }

    pub fn compress_retry(self: &Arc<Self>, id: u32) -> Result<(), Localized> {
        let mut queue = self.compress.lock().map_err(|_| internal_error())?;
        if !queue.requests.contains_key(&id) {
            return Err(Localized::new("clip_unknown"));
        }
        let Some(position) = queue.jobs.iter().position(|job| {
            job.id == id && matches!(job.state, JobState::Failed { .. } | JobState::Cancelled)
        }) else {
            return Ok(());
        };
        self.ensure_worker(&mut queue)?;
        let job = &mut queue.jobs[position];
        job.state = JobState::Queued;
        self.emit_job(job);
        Ok(())
    }

    fn emit_job(&self, job: &CompressJob) {
        self.shell.emit(&AppEvent::CompressChanged(job.clone()));
    }

    fn ensure_worker(self: &Arc<Self>, queue: &mut CompressQueue) -> Result<(), Localized> {
        if queue.worker {
            return Ok(());
        }
        let (core, writing) = (self.clone(), self.writers.clone());
        std::thread::Builder::new()
            .name("palaclips-compress".into())
            .spawn(move || {
                run_queue(&core, AppCore::encoders);
                drop(writing);
            })
            .map_err(|error| {
                tracing::warn!(%error, "file de compression non démarrée");
                internal_error()
            })?;
        queue.worker = true;
        Ok(())
    }

    fn finished_output(&self, id: u32) -> Result<PathBuf, Localized> {
        let queue = self.compress.lock().map_err(|_| internal_error())?;
        queue
            .jobs
            .iter()
            .find_map(|job| match &job.state {
                JobState::Done { path, .. } if job.id == id => Some(PathBuf::from(path)),
                _ => None,
            })
            .ok_or_else(|| Localized::new("clip_unknown"))
    }

    pub fn compress_copy(&self, id: u32) -> Result<(), Localized> {
        Ok(self.shell.copy_files(&[self.finished_output(id)?])?)
    }

    pub fn compress_reveal(&self, id: u32) -> Result<(), Localized> {
        explorer::reveal(&self.finished_output(id)?)
    }

    fn update_job(&self, id: u32, state: JobState) {
        let Ok(mut queue) = self.compress.lock() else {
            return;
        };
        if let Some(job) = queue.jobs.iter_mut().find(|job| job.id == id) {
            job.state = state;
            self.emit_job(job);
        }
    }

    fn next_request(&self) -> Option<(u32, CompressRequest, Arc<AtomicBool>)> {
        let mut queue = self.compress.lock().ok()?;
        let id = queue
            .jobs
            .iter()
            .find(|job| matches!(job.state, JobState::Queued))
            .map(|job| job.id);
        let Some(id) = id else {
            queue.worker = false;
            queue.running = None;
            return None;
        };
        let Some(request) = queue.requests.get(&id).cloned().map(request_of) else {
            queue.worker = false;
            return None;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        queue.running = Some((id, cancel.clone()));
        Some((id, request, cancel))
    }
}

fn run_queue(
    core: &AppCore,
    read_encoders: impl Fn(&AppCore) -> Result<Vec<EncoderInfo>, Localized>,
) {
    while let Some((id, request, cancel)) = core.next_request() {
        core.update_job(
            id,
            JobState::Running {
                attempt: 1,
                fraction: 0.0,
            },
        );
        let encoders = match read_encoders(core) {
            Ok(encoders) => encoders,
            Err(error) => {
                tracing::warn!(%error, "encodeurs introuvables pour la compression");
                core.update_job(id, JobState::Failed { error });
                continue;
            }
        };
        let mut reported = (0, -1.0);
        let mut report = |step: CompressProgress| {
            if step.attempt != reported.0 || step.fraction - reported.1 >= PROGRESS_STEP {
                reported = (step.attempt, step.fraction);
                let CompressProgress { attempt, fraction } = step;
                core.update_job(id, JobState::Running { attempt, fraction });
            }
        };
        let result = guarded(&request.source, &request.output, || {
            compress(&request, &encoders, &mut report, &cancel)
        });
        if result.is_ok() {
            core.library_changed(std::slice::from_ref(&request.output));
        }
        core.update_job(id, ended(result));
    }
}

fn ended(result: Result<CompressResult, Localized>) -> JobState {
    match result {
        Ok(result) => JobState::Done {
            path: result.path,
            bytes: result.bytes,
            attempts: result.attempts,
            warnings: told(&result.losses, &TOLD),
        },
        Err(error) if error.code == "compress_cancelled" => JobState::Cancelled,
        Err(error) => JobState::Failed { error },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let (_, request, _) = app.core.next_request().expect("request");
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
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_engine::EngineError;
use palaclips_engine::encode::EncoderInfo;
use palaclips_engine::events::Localized;
use palaclips_engine::library::{
    AudioSelection, CompressCodec, CompressPlan, CompressProgress, CompressResult, Quality,
    SourceInfo, compress, plan_compression, probe_source, thumbnail_from_file,
};
use palaclips_engine::paths::thumbnail_in;
use serde::{Deserialize, Serialize};

use crate::actions::{about_clips, incomplete_clip};
use crate::clips::{CLIPBOARD_FAILED, COPY_KEPT};
use crate::rendering::{Told, guarded, told};
use crate::shell::AppEvent;
use crate::{AppCore, explorer, internal_error};

mod asked;
mod drafted;
pub use asked::{Asked, forget_copies};
pub use drafted::Probed;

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
    pub asked: Option<Asked>,
    #[serde(flatten)]
    pub state: JobState,
}

impl CompressJob {
    pub fn is_finished(&self) -> bool {
        !matches!(self.state, JobState::Queued | JobState::Running { .. })
    }

    pub fn is_in_the_clipboard(&self) -> bool {
        let copies = self.asked.is_some_and(|asked| asked.copies);
        let refused = |warning: &Localized| warning.code == CLIPBOARD_FAILED;
        matches!(&self.state, JobState::Done { warnings, .. } if copies && !warnings.iter().any(refused))
    }

    pub(crate) fn was_not_copied(&self) -> bool {
        let copies = self.asked.is_some_and(|asked| asked.copies);
        matches!(self.state, JobState::Done { .. }) && copies && !self.is_in_the_clipboard()
    }

    pub(crate) fn forget_the_clipboard(&mut self) {
        if let JobState::Done { warnings, .. } = &mut self.state {
            warnings.retain(|warning| warning.code != CLIPBOARD_FAILED);
        }
    }

    // What someone has to read when the queue is not there to show it.
    pub fn trouble(&self) -> Vec<Localized> {
        match &self.state {
            JobState::Failed { error } => {
                vec![about_clips(std::slice::from_ref(&self.source), error)]
            }
            JobState::Done { warnings, .. } => {
                let warnings = warnings.iter();
                warnings
                    .map(|warning| match warning.code {
                        // Compressed all the same: only the copy is left to do again.
                        CLIPBOARD_FAILED => {
                            let kept = Localized {
                                code: COPY_KEPT,
                                ..warning.clone()
                            };
                            about_clips(std::slice::from_ref(&self.source), &kept)
                        }
                        _ => incomplete_clip(&self.source, warning),
                    })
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
    #[serde(skip)]
    pub asked: Option<Asked>,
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

    pub(crate) fn is_compressing(&self) -> bool {
        self.compress_jobs().iter().any(|job| !job.is_finished())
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
                asked: input.asked,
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
                if job.is_finished() {
                    requests.remove(&job.id);
                }
                !job.is_finished()
            });
        }
    }

    pub fn compress_remove(&self, id: u32) {
        if let Ok(mut queue) = self.compress.lock() {
            let mut jobs = queue.jobs.iter();
            if jobs.any(|job| job.id == id && job.is_finished()) {
                queue.jobs.retain(|job| job.id != id);
                queue.requests.remove(&id);
            }
        }
    }

    // Their parts were chosen on a video that is no longer there.
    pub(crate) fn forget_tries_on(&self, clip: &Path) {
        for job in self.compress_jobs() {
            let retries = matches!(job.state, JobState::Failed { .. } | JobState::Cancelled);
            if retries && Path::new(&job.source) == clip {
                self.compress_remove(job.id);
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
                tracing::warn!(%error, "compression queue not started");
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
        self.copy_written(&[self.finished_output(id)?])?;
        if let Ok(mut queue) = self.compress.lock()
            && let Some(job) = queue.jobs.iter_mut().find(|job| job.id == id)
        {
            let copied = job.is_in_the_clipboard();
            job.forget_the_clipboard();
            if job.is_in_the_clipboard() != copied {
                self.emit_job(job);
            }
        }
        Ok(())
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

    fn next_request(&self) -> Option<(u32, CompressInput, Arc<AtomicBool>)> {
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
        let Some(input) = queue.requests.get(&id).cloned() else {
            queue.worker = false;
            return None;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        queue.running = Some((id, cancel.clone()));
        Some((id, input, cancel))
    }
}

fn run_queue(
    core: &AppCore,
    read_encoders: impl Fn(&AppCore) -> Result<Vec<EncoderInfo>, Localized>,
) {
    while let Some((id, input, cancel)) = core.next_request() {
        core.update_job(
            id,
            JobState::Running {
                attempt: 1,
                fraction: 0.0,
            },
        );
        let copies = input.asked.is_some_and(|asked| asked.copies);
        let ready = core
            .request_of(input)
            .and_then(|request| Ok((request, read_encoders(core)?)));
        let (request, encoders) = match ready {
            Ok(ready) => ready,
            Err(error) => {
                tracing::warn!(%error, "the compression could not be prepared");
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
        if result.is_ok() && !copies {
            core.library_changed(std::slice::from_ref(&request.output));
        }
        let mut state = ended(result);
        if copies {
            core.hand_over(&mut state);
        }
        core.update_job(id, state);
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
mod tests;

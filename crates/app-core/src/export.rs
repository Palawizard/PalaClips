use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_engine::config::check_file_name;
use palaclips_engine::encode::EncoderInfo;
use palaclips_engine::events::Localized;
use palaclips_engine::library::{ExportRequest, Losses, export_clip, free_path};
use serde::{Deserialize, Serialize};

use crate::actions::{about_clips, incomplete_clip};
use crate::i18n::text;
use crate::rendering::{Told, guarded, told};
use crate::shell::AppEvent;
use crate::{AppCore, internal_error};

pub(crate) const CANCELLED: &str = "export_cancelled";
const PROGRESS_STEP: f64 = 0.01;
pub(crate) const TOLD: Told = Told {
    starts_late: "export_starts_late",
    shorter: "export_shorter",
    sound_late: "export_sound_late",
};

#[derive(Debug, Clone, Deserialize)]
pub struct ExportInput {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub replaces: bool,
    pub start_secs: f64,
    pub end_secs: f64,
    pub precise: bool,
    pub tracks: Vec<usize>,
    #[serde(default)]
    pub gains: Vec<f32>,
    pub mix: bool,
    pub mix_title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportProgress {
    pub id: u32,
    pub progress: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportFinished {
    pub id: u32,
    #[serde(skip)]
    pub source: String,
    pub path: Option<String>,
    #[serde(skip)]
    pub replaced: bool,
    pub error: Option<Localized>,
    pub warnings: Vec<Localized>,
}

#[derive(Debug)]
pub(crate) struct Running {
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) output: PathBuf,
    pub(crate) replaces: bool,
}

// What a video has to itself until it ends.
pub(crate) struct Reserved {
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) output: PathBuf,
}

pub(crate) fn by_steps(mut report: impl FnMut(f64)) -> impl FnMut(f64) {
    let mut reported = -1.0;
    move |progress| {
        if progress - reported >= PROGRESS_STEP || progress >= 1.0 {
            reported = progress;
            report(progress);
        }
    }
}

impl ExportFinished {
    // What someone has to read when the export bar is not there to show it.
    pub fn trouble(self) -> Vec<Localized> {
        let failure = self.failure();
        if self.source.is_empty() {
            return failure
                .cloned()
                .map_or(self.warnings, |failure| vec![failure]);
        }
        let failed = failure.map(|error| about_clips(std::slice::from_ref(&self.source), error));
        let warnings = self.warnings.iter();
        let incomplete = warnings.map(|warning| incomplete_clip(&self.source, warning));
        failed.into_iter().chain(incomplete).collect()
    }

    // An export that someone cancelled did not fail.
    pub fn failure(&self) -> Option<&Localized> {
        let error = self.error.as_ref();
        error.filter(|error| error.code != CANCELLED)
    }

    pub fn was_cancelled(&self) -> bool {
        self.error.is_some() && self.failure().is_none()
    }
}

impl AppCore {
    pub fn start_export(self: &Arc<Self>, input: ExportInput) -> Result<u32, Localized> {
        let source = self.known_clip(&input.path)?;
        let name = if input.replaces {
            let stem = source.file_stem().unwrap_or_default().to_string_lossy();
            format!("{stem}_{}", text(self.language(), "export.suffix"))
        } else {
            input.name.trim().to_owned()
        };
        check_file_name(&name)?;
        let wanted = source.with_file_name(format!("{name}.mp4"));
        let encoders = if input.precise {
            self.encoders()?
        } else {
            Vec::new()
        };
        let id = self.next_video();
        let Reserved { cancel, output } = self.reserve(id, &wanted, input.replaces)?;
        let request = ExportRequest {
            source,
            output,
            start_secs: input.start_secs,
            end_secs: input.end_secs,
            precise: input.precise,
            tracks: input.tracks,
            gains: input.gains,
            mix: input.mix,
            mix_title: input.mix_title,
            mix_kbps: self.config().audio.bitrate_kbps,
        };
        self.write_apart(id, move |core| {
            let written = core.export(id, &request, &encoders, &cancel);
            core.end_export(id, &request, written, input.replaces.then_some(&*cancel));
        })?;
        Ok(id)
    }

    pub(crate) fn next_video(&self) -> u32 {
        self.next_export.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn reserve(
        &self,
        id: u32,
        wanted: &Path,
        replaces: bool,
    ) -> Result<Reserved, Localized> {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut exports = self.exports.lock().map_err(|_| internal_error())?;
        let output = free_path(wanted, |path| {
            exports.values().any(|running| running.output == path)
        });
        let running = Running {
            cancel: cancel.clone(),
            output: output.clone(),
            replaces,
        };
        exports.insert(id, running);
        Ok(Reserved { cancel, output })
    }

    pub(crate) fn write_apart(
        self: &Arc<Self>,
        id: u32,
        write: impl FnOnce(&Self) + Send + 'static,
    ) -> Result<(), Localized> {
        let (core, writing) = (self.clone(), self.writers.clone());
        let started = std::thread::Builder::new()
            .name("palaclips-export".into())
            .spawn(move || {
                write(&core);
                drop(writing);
            });
        started.map(drop).map_err(|error| {
            tracing::warn!(%error, "video not started");
            self.forget_export(id);
            internal_error()
        })
    }

    fn export(
        &self,
        id: u32,
        request: &ExportRequest,
        encoders: &[EncoderInfo],
        cancel: &AtomicBool,
    ) -> Result<Losses, Localized> {
        let mut report = by_steps(|progress| {
            let moved = ExportProgress { id, progress };
            self.shell.emit(&AppEvent::ExportProgress(moved));
        });
        guarded(&request.source, &request.output, || {
            export_clip(request, encoders, &mut report, cancel)
        })
    }

    fn end_export(
        &self,
        id: u32,
        request: &ExportRequest,
        written: Result<Losses, Localized>,
        replaces: Option<&AtomicBool>,
    ) {
        let warnings = written.as_ref().map(|losses| told(losses, &TOLD));
        let warnings = warnings.unwrap_or_default();
        let was_written = written.is_ok();
        let extract = || Some(request.output.clone());
        let mut changed = vec![request.output.clone()];
        let mut replaced = false;
        let (path, error) = match (written, replaces) {
            (Err(error), _) => (None, Some(error)),
            (Ok(_), None) => (extract(), None),
            // The original has what is missing here: it does not go to the recycle bin.
            (Ok(_), Some(_)) if !warnings.is_empty() => {
                (extract(), Some(Localized::new("replace_incomplete")))
            }
            (Ok(_), Some(cancel)) => {
                let ended = self.replace_original(request, cancel);
                changed.extend(ended.changed);
                replaced = ended.replaced;
                (ended.path, ended.error)
            }
        };
        // The quota may already be over: it would take the original that was just said to be kept.
        let gave_up = error.as_ref().is_some_and(|error| error.code != CANCELLED);
        if was_written && replaces.is_some() && gave_up {
            self.keep_from_the_quota(changed.iter().chain([&request.source]));
        }
        self.forget_export(id);
        // The quota waited for the end of a replacement, whatever this end is.
        if path.is_some() || replaces.is_some() {
            self.library_changed(&changed);
        }
        self.shell.emit(&AppEvent::ExportFinished(ExportFinished {
            id,
            source: request.source.to_string_lossy().into_owned(),
            path: path.map(|path| path.to_string_lossy().into_owned()),
            replaced,
            error,
            warnings,
        }));
    }

    pub(crate) fn keep_from_the_quota<'a>(&self, files: impl Iterator<Item = &'a PathBuf>) {
        let spared = self.with_library(|library| {
            files.for_each(|file| library.spare(file.clone()));
            Ok(())
        });
        if let Err(error) = spared {
            tracing::warn!(%error, "clips not protected from the quota");
        }
    }

    // The extract is beside its clip until it takes its place: together, they would push another clip out.
    pub(crate) fn is_replacing(&self) -> bool {
        let exports = self.exports.lock();
        exports.is_ok_and(|exports| exports.values().any(|running| running.replaces))
    }

    pub(crate) fn forget_export(&self, id: u32) {
        if let Ok(mut exports) = self.exports.lock() {
            exports.remove(&id);
        }
    }

    pub(crate) fn cancel_every_export(&self) {
        if let Ok(exports) = self.exports.lock() {
            for running in exports.values() {
                running.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn cancel_export(&self, id: u32) {
        if let Ok(exports) = self.exports.lock()
            && let Some(running) = exports.get(&id)
        {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use palaclips_engine::library::partial_path;

    use crate::testing::{Scratch, TestApp, write_clip};

    fn input(path: &Path, name: &str) -> ExportInput {
        ExportInput {
            path: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            replaces: false,
            start_secs: 0.0,
            end_secs: 0.5,
            precise: false,
            tracks: vec![0],
            gains: Vec::new(),
            mix: false,
            mix_title: String::new(),
        }
    }

    #[test]
    fn an_export_only_reads_a_clip_of_the_library_and_stays_in_its_folder() {
        let app = TestApp::new("export-refused");
        let clip = app.clip("export");
        let stranger = app.dir.join("stranger.mp4");
        write_clip(&stranger);
        app.core.open_library().expect("library");
        app.shell.clear();

        let refused = app.core.start_export(input(&stranger, "copy"));
        assert_eq!(refused.expect_err("stranger").code, "clip_unknown");
        for name in ["", "CON", r"..\..\evil", "../evil", r"C:\evil"] {
            assert!(
                app.core.start_export(input(&clip, name)).is_err(),
                "{name:?}"
            );
        }
        assert!(app.shell.events().is_empty());
        assert!(app.core.exports.lock().expect("exports").is_empty());
    }

    #[test]
    fn trouble_left_for_someone_else_names_the_clip() {
        let ended = |error: Option<&'static str>| ExportFinished {
            id: 1,
            source: r"C:\Clips\Fortnite\Victoire.mp4".into(),
            path: None,
            replaced: false,
            error: error.map(Localized::new),
            warnings: vec![Localized::new("export_shorter").with("seconds", 2)],
        };
        let failed = ExportFinished {
            warnings: Vec::new(),
            ..ended(Some("disk_full"))
        };
        let failed = failed.trouble();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].code, "clip_failed");
        assert_eq!(failed[0].params["clip"], "Victoire.mp4");
        assert_eq!(failed[0].params["reason"]["code"], "disk_full");
        let unnamed = ExportFinished {
            source: String::new(),
            ..ended(Some("disk_full"))
        };
        assert_eq!(unnamed.trouble()[0].code, "disk_full");
        let warned = ended(None).trouble();
        assert_eq!(warned.len(), 1);
        assert_eq!(warned[0].code, "clip_incomplete");
        assert_eq!(warned[0].params["clip"], "Victoire.mp4");
        assert_eq!(warned[0].params["reason"]["code"], "export_shorter");
        let kept = ExportFinished {
            path: Some("extract.mp4".into()),
            ..ended(Some("replace_incomplete"))
        };
        let codes: Vec<_> = kept.trouble().iter().map(|told| told.code).collect();
        assert_eq!(codes, ["clip_failed", "clip_incomplete"]);
        let cancelled = ExportFinished {
            warnings: Vec::new(),
            ..ended(Some("export_cancelled"))
        };
        assert!(cancelled.trouble().is_empty());
    }

    fn finished(app: &TestApp) -> ExportFinished {
        app.shell
            .wait_for(|event| matches!(event, AppEvent::ExportFinished(_)));
        let events = app.shell.events();
        let finished = events.into_iter().find_map(|event| match event {
            AppEvent::ExportFinished(finished) => Some(finished),
            _ => None,
        });
        finished.expect("finished")
    }

    #[test]
    fn an_exported_clip_is_announced_and_joins_the_library() {
        let app = TestApp::new("export-done");
        let clip = app.video_clip("source");
        app.core.open_library().expect("library");
        let input = ExportInput {
            tracks: Vec::new(),
            ..input(&clip, "copy")
        };
        let id = app.core.start_export(input).expect("started");
        let finished = finished(&app);
        assert_eq!((finished.id, finished.error.is_none()), (id, true));
        let copy = clip.with_file_name("copy.mp4");
        assert_eq!(finished.path.as_deref(), copy.to_str());
        assert!(copy.is_file());
        assert!(app.core.get_clip(&copy.to_string_lossy()).is_ok());
        assert!(app.core.exports.lock().expect("exports").is_empty());
    }

    #[test]
    fn leaving_during_an_export_leaves_no_partial_file() {
        let app = TestApp::new("export-leaving");
        let clip = app.video_clip("source");
        app.core.open_library().expect("library");
        app.core
            .start_export(input(&clip, "copy"))
            .expect("started");
        app.core.shutdown();
        assert_eq!(Arc::strong_count(&app.core.writers), 1);
        assert!(!partial_path(&clip.with_file_name("copy.mp4")).exists());
        let ended = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
        app.shell.wait_for_all(1, ended);
    }

    #[test]
    fn a_failed_export_says_why_and_is_forgotten() {
        let app = TestApp::new("export-failed");
        let clip = app.video_clip("source");
        app.core.open_library().expect("library");
        let input = ExportInput {
            start_secs: 50.0,
            end_secs: 40.0,
            ..input(&clip, "copy")
        };
        app.core.start_export(input).expect("started");
        let finished = finished(&app);
        assert!(finished.path.is_none() && finished.error.is_some());
        assert!(app.core.exports.lock().expect("exports").is_empty());
        assert_eq!(finished.source, clip.to_string_lossy());
        assert_eq!(finished.trouble()[0].params["clip"], "source.mp4");
    }

    #[test]
    fn cancelling_an_export_leaves_the_others_running() {
        let app = TestApp::new("export-cancel");
        let flags = [1, 2].map(|id| app.running_export(id));
        app.core.cancel_export(2);
        assert_eq!(
            flags.map(|flag| flag.load(Ordering::Relaxed)),
            [false, true]
        );
    }

    #[test]
    fn an_export_never_takes_the_name_of_an_existing_file() {
        let dir = Scratch::new("export-name");
        let wanted = dir.join("a.mp4");
        let free = |_: &Path| false;
        assert_eq!(free_path(&wanted, free), wanted);
        std::fs::write(&wanted, b"").expect("first");
        std::fs::write(dir.join("a_2.part.mp4"), b"").expect("second, being written");
        assert_eq!(free_path(&wanted, free), dir.join("a_3.mp4"));
        let third_taken = |path: &Path| path == dir.join("a_3.mp4");
        assert_eq!(free_path(&wanted, third_taken), dir.join("a_4.mp4"));
    }

    #[test]
    fn two_exports_of_the_same_name_write_two_files() {
        let app = TestApp::new("export-twice");
        let clip = app.video_clip("source");
        app.core.open_library().expect("library");
        let asked = || ExportInput {
            tracks: Vec::new(),
            ..input(&clip, "copy")
        };
        app.core.start_export(asked()).expect("first");
        app.core.start_export(asked()).expect("second");
        app.shell
            .wait_for_all(2, |event| matches!(event, AppEvent::ExportFinished(_)));
        let mut written: Vec<String> = app
            .shell
            .events()
            .into_iter()
            .filter_map(|event| match event {
                AppEvent::ExportFinished(finished) => finished.path,
                _ => None,
            })
            .collect();
        written.sort();
        let named = |name: &str| clip.with_file_name(name).to_string_lossy().into_owned();
        assert_eq!(written, [named("copy.mp4"), named("copy_2.mp4")]);
    }
}

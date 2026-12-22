use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_engine::config::check_file_name;
use palaclips_engine::encode::EncoderInfo;
use palaclips_engine::events::Localized;
use palaclips_engine::library::{ExportRequest, Exported, export_clip, partial_path};
use serde::{Deserialize, Serialize};

use crate::actions::about_clips;
use crate::shell::AppEvent;
use crate::{AppCore, internal_error};

const PROGRESS_STEP: f64 = 0.01;

#[derive(Debug, Clone, Deserialize)]
pub struct ExportInput {
    pub path: String,
    pub name: String,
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
    pub error: Option<Localized>,
    pub warnings: Vec<Localized>,
}

#[derive(Debug)]
pub(crate) struct Running {
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) output: PathBuf,
}

fn warnings(exported: &Exported) -> Vec<Localized> {
    let shorter = exported.missing_secs.map(|missing| {
        Localized::new("export_shorter").with("seconds", (missing * 10.0).round() / 10.0)
    });
    let late = sound_late("export_sound_late", &exported.late_tracks);
    let starts_late = starts_late("export_starts_late", exported.late_start_secs);
    starts_late.into_iter().chain(shorter).chain(late).collect()
}

pub(crate) fn starts_late(code: &'static str, late_secs: Option<f64>) -> Option<Localized> {
    late_secs.map(|late| Localized::new(code).with("seconds", (late * 10.0).round() / 10.0))
}

pub(crate) fn sound_late(code: &'static str, tracks: &[usize]) -> Option<Localized> {
    let late: Vec<String> = tracks.iter().map(|track| (track + 1).to_string()).collect();
    (!late.is_empty()).then(|| Localized::new(code).with("tracks", late.join(", ")))
}

impl ExportFinished {
    // What someone has to read when the export bar is not there to show it.
    pub fn trouble(self) -> Vec<Localized> {
        let clips: &[String] = if self.source.is_empty() {
            &[]
        } else {
            std::slice::from_ref(&self.source)
        };
        let told = match self.failure() {
            Some(failure) => std::slice::from_ref(failure),
            None => self.warnings.as_slice(),
        };
        told.iter().map(|error| about_clips(clips, error)).collect()
    }

    // Someone who cancels an export does not have to be told that it stopped.
    pub fn failure(&self) -> Option<&Localized> {
        let error = self.error.as_ref();
        error.filter(|error| error.code != "export_cancelled")
    }
}

impl AppCore {
    pub fn start_export(self: &Arc<Self>, input: ExportInput) -> Result<u32, Localized> {
        let source = self.known_clip(&input.path)?;
        let name = input.name.trim();
        check_file_name(name)?;
        let wanted = source.with_file_name(format!("{name}.mp4"));
        let encoders = if input.precise {
            self.encoders()?
        } else {
            Vec::new()
        };
        let id = self.next_export.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let output = {
            let mut exports = self.exports.lock().map_err(|_| internal_error())?;
            let output = unique_path(&wanted, |path| {
                exports.values().any(|running| running.output == path)
            });
            let (cancel, reserved) = (cancel.clone(), output.clone());
            exports.insert(
                id,
                Running {
                    cancel,
                    output: reserved,
                },
            );
            output
        };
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
        let core = self.clone();
        std::thread::Builder::new()
            .name("palaclips-export".into())
            .spawn(move || core.export(id, &request, &encoders, &cancel))
            .map_err(|error| {
                tracing::warn!(%error, "export non démarré");
                self.forget_export(id);
                internal_error()
            })?;
        Ok(id)
    }

    fn export(
        &self,
        id: u32,
        request: &ExportRequest,
        encoders: &[EncoderInfo],
        cancel: &AtomicBool,
    ) {
        let mut reported = -1.0;
        let mut report = |progress: f64| {
            if progress - reported >= PROGRESS_STEP || progress >= 1.0 {
                reported = progress;
                let moved = ExportProgress { id, progress };
                self.shell.emit(&AppEvent::ExportProgress(moved));
            }
        };
        let result = guarded(&request.source, &request.output, || {
            export_clip(request, encoders, &mut report, cancel)
        });
        self.forget_export(id);
        if result.is_ok() {
            self.library_changed(std::slice::from_ref(&request.output));
        }
        let path = result
            .is_ok()
            .then(|| request.output.to_string_lossy().into_owned());
        self.shell.emit(&AppEvent::ExportFinished(ExportFinished {
            id,
            source: request.source.to_string_lossy().into_owned(),
            path,
            warnings: result.as_ref().map(warnings).unwrap_or_default(),
            error: result.err(),
        }));
    }

    fn forget_export(&self, id: u32) {
        if let Ok(mut exports) = self.exports.lock() {
            exports.remove(&id);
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

// A panic leaves the partial file that the engine removes itself after an error.
fn guarded<T>(
    source: &Path,
    output: &Path,
    export: impl FnOnce() -> palaclips_engine::Result<T>,
) -> Result<T, Localized> {
    let source = source.display();
    let result = match catch_unwind(AssertUnwindSafe(export)) {
        Ok(result) => result.map_err(|error| {
            tracing::warn!(%error, %source, "export impossible");
            error.localized()
        }),
        Err(_) => {
            tracing::error!(%source, "export interrompu par une panique");
            Err(internal_error())
        }
    };
    if result.is_err() {
        forget_partial(output);
    }
    result
}

// A partial file left behind would keep its name taken for every later export.
fn forget_partial(output: &Path) {
    let partial = partial_path(output);
    if let Err(error) = std::fs::remove_file(&partial)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, partial = %partial.display(), "fichier partiel de l'export non retiré");
    }
}

fn unique_path(wanted: &Path, reserved: impl Fn(&Path) -> bool) -> PathBuf {
    let stem = wanted
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut path = wanted.to_path_buf();
    let mut index = 2;
    while path.exists() || partial_path(&path).exists() || reserved(&path) {
        path = wanted.with_file_name(format!("{stem}_{index}.mp4"));
        index += 1;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Scratch, TestApp, write_clip};

    fn input(path: &Path, name: &str) -> ExportInput {
        ExportInput {
            path: path.to_string_lossy().into_owned(),
            name: name.to_owned(),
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
            error: error.map(Localized::new),
            warnings: vec![Localized::new("export_shorter").with("seconds", 2)],
        };
        let failed = ended(Some("disk_full")).trouble();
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
        assert_eq!(warned[0].code, "clip_failed");
        assert_eq!(warned[0].params["clip"], "Victoire.mp4");
        assert_eq!(warned[0].params["reason"]["code"], "export_shorter");
        let cancelled = ExportFinished {
            warnings: Vec::new(),
            ..ended(Some("export_cancelled"))
        };
        assert!(cancelled.trouble().is_empty());
    }

    #[test]
    fn an_export_that_panics_ends_with_an_error_and_leaves_no_partial_file() {
        let dir = Scratch::new("export-panic");
        let output = dir.join("extrait.mp4");
        let ended = guarded::<()>(&dir.join("source.mp4"), &output, || {
            std::fs::write(partial_path(&output), b"half").expect("partial");
            panic!("export")
        });
        assert_eq!(ended.expect_err("panic").code, "internal_error");
        assert!(!partial_path(&output).exists());
        assert_eq!(unique_path(&output, |_| false), output);
        let done = guarded(&dir.join("source.mp4"), &output, || {
            std::fs::write(partial_path(&output), b"whole")?;
            Ok(7)
        });
        assert_eq!(done, Ok(7));
        assert!(partial_path(&output).exists(), "only a failure removes it");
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
        assert_eq!(unique_path(&wanted, free), wanted);
        std::fs::write(&wanted, b"").expect("first");
        std::fs::write(dir.join("a_2.part.mp4"), b"").expect("second, being written");
        assert_eq!(unique_path(&wanted, free), dir.join("a_3.mp4"));
        let third_taken = |path: &Path| path == dir.join("a_3.mp4");
        assert_eq!(unique_path(&wanted, third_taken), dir.join("a_4.mp4"));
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

    #[test]
    fn a_short_or_late_export_is_told_with_its_numbers() {
        let told = warnings(&Exported {
            late_start_secs: Some(1.46),
            missing_secs: Some(2.04),
            late_tracks: vec![1, 3],
        });
        let texts: Vec<String> = told
            .iter()
            .map(|warning| crate::i18n::render(crate::i18n::Language::Fr, warning))
            .collect();
        assert_eq!(
            texts,
            [
                "L'extrait commence plus tard que demandé : la première image lisible du clip arrive 1.5 s après le début de la découpe.",
                "L'extrait est plus court que demandé : le clip s'arrête 2 s avant la fin de la découpe.",
                "Du son manque dans l'extrait : il arrive trop tard dans le fichier (pistes : 2, 4).",
            ]
        );
        assert!(warnings(&Exported::default()).is_empty());
    }
}

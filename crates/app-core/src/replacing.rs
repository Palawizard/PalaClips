use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use palaclips_engine::EngineError;
use palaclips_engine::events::Localized;
use palaclips_engine::library::{ExportRequest, NotReplaced, free_path};

use crate::AppCore;
use crate::export::CANCELLED;
use crate::shell::AppEvent;

// The time a player takes to close, and whatever else reads a new file for a moment.
const PATIENCE: Duration = Duration::from_secs(5);
const NEXT_TRY: Duration = Duration::from_millis(50);

pub(crate) struct Replacement {
    pub(crate) path: Option<PathBuf>,
    pub(crate) replaced: bool,
    pub(crate) error: Option<Localized>,
    pub(crate) changed: Vec<PathBuf>,
}

struct Refused {
    error: Localized,
    // Where the original is when it could not come back under its own name.
    aside: Option<PathBuf>,
    in_place: bool,
}

impl From<Localized> for Refused {
    fn from(error: Localized) -> Self {
        Self {
            error,
            aside: None,
            in_place: false,
        }
    }
}

impl AppCore {
    // On failure the clip is as it was, and the extract stays beside it.
    pub(crate) fn replace_original(
        &self,
        request: &ExportRequest,
        cancel: &AtomicBool,
    ) -> Replacement {
        let (clip, extract) = (&request.source, &request.output);
        let mut changed = vec![clip.clone()];
        let Err(Refused {
            error,
            aside,
            in_place: replaced,
        }) = self.keep_trying(request, cancel)
        else {
            return Replacement {
                path: Some(clip.clone()),
                replaced: true,
                error: None,
                changed,
            };
        };
        let cancelled = error.code == CANCELLED;
        if cancelled {
            drop_extract(extract);
        }
        if replaced {
            self.forget_tries_on(clip);
        }
        let left = if replaced { clip } else { extract };
        changed.extend(aside);
        Replacement {
            path: (!cancelled && left.exists()).then(|| left.clone()),
            replaced,
            error: Some(error),
            changed,
        }
    }

    fn keep_trying(&self, request: &ExportRequest, cancel: &AtomicBool) -> Result<(), Refused> {
        let clip = &request.source;
        let source = clip.to_string_lossy().into_owned();
        self.shell.emit(&AppEvent::ExportReplaces(source));
        let limit = Instant::now() + PATIENCE;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::ExportCancelled.localized().into());
            }
            let tried = self.try_to_replace(clip, request).inspect_err(|error| {
                let (clip, extract) = (clip.display(), request.output.display());
                tracing::warn!(%error, %clip, %extract, "original not replaced, the library failed");
            });
            match tried? {
                Err(NotReplaced {
                    error: EngineError::ClipBusy(_),
                    ..
                }) if Instant::now() < limit => std::thread::sleep(NEXT_TRY),
                Ok(()) => {
                    self.forget_tries_on(clip);
                    return Ok(());
                }
                Err(failed) => {
                    return Err(Refused {
                        in_place: failed.in_place,
                        ..refused(&failed.error, request)
                    });
                }
            }
        }
    }

    fn try_to_replace(
        &self,
        clip: &Path,
        request: &ExportRequest,
    ) -> Result<Result<(), NotReplaced>, Localized> {
        // A cut that waits for its turn was chosen on the original.
        let jobs = self.compress_jobs();
        let mut waiting = jobs.iter().filter(|job| !job.is_finished());
        if waiting.any(|job| Path::new(&job.source) == clip) {
            return Ok(Err(EngineError::ClipBusy(String::new()).into()));
        }
        let stem = clip.file_stem().unwrap_or_default().to_string_lossy();
        let aside = clip.with_file_name(format!("{stem}_original.mp4"));
        let aside = free_path(&aside, |_| false);
        self.with_library(|library| {
            let known = library.clip(clip)?.ok_or(EngineError::FileMissing)?;
            let keeps_mix = !request.mix && request.tracks.len() == known.tracks.len();
            let recycle = |path: &Path| self.shell.recycle_or_refuse(path);
            Ok(library.replace(clip, &request.output, &aside, keeps_mix, recycle))
        })
    }
}

fn refused(error: &EngineError, request: &ExportRequest) -> Refused {
    let (clip, extract) = (request.source.display(), request.output.display());
    tracing::warn!(%error, %clip, %extract, "original not replaced");
    let of_the_extract = request.output.file_name().unwrap_or_default();
    match error {
        EngineError::ClipBusy(name) if of_the_extract == name.as_str() => {
            Localized::new("replace_extract_in_use").into()
        }
        EngineError::ClipBusy(_) => Localized::new("replace_in_use").into(),
        EngineError::NoRecycleBin => Localized::new("replace_no_bin").into(),
        EngineError::NotRecycled(_) => Localized::new("replace_not_recycled").into(),
        EngineError::Io(_) if !request.output.exists() && request.source.exists() => {
            Localized::new("replace_extract_gone").into()
        }
        EngineError::Io(error) => Localized::new("replace_failed")
            .with("detail", error.to_string())
            .into(),
        EngineError::OriginalAside(name) => Refused {
            aside: Some(request.source.with_file_name(name)),
            ..error.localized().into()
        },
        EngineError::FileMissing if request.source.exists() => {
            Localized::new("replace_extract_gone").into()
        }
        error => error.localized().into(),
    }
}

// An antivirus or the indexer of Windows reads a file that was just written.
fn drop_extract(extract: &Path) {
    let limit = Instant::now() + PATIENCE;
    while let Err(error) = std::fs::remove_file(extract) {
        if error.kind() == ErrorKind::NotFound {
            return;
        }
        if Instant::now() >= limit {
            tracing::warn!(%error, extract = %extract.display(), "cancelled extract not removed");
            return;
        }
        std::thread::sleep(NEXT_TRY);
    }
}

#[cfg(test)]
mod tests;

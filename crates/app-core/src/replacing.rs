use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use palaclips_engine::EngineError;
use palaclips_engine::events::Localized;
use palaclips_engine::library::ExportRequest;

use crate::AppCore;
use crate::export::unique_path;
use crate::shell::AppEvent;

// The time a player takes to close, and whatever else reads a new file for a moment.
const PATIENCE: Duration = Duration::from_secs(5);
const NEXT_TRY: Duration = Duration::from_millis(50);

impl AppCore {
    // On failure the clip is as it was, and the extract stays beside it.
    pub(crate) fn replace_original(
        &self,
        request: &ExportRequest,
        cancel: &AtomicBool,
    ) -> Result<(), Localized> {
        let clip = &request.source;
        let source = clip.to_string_lossy().into_owned();
        self.shell.emit(&AppEvent::ExportReplaces(source));
        let limit = Instant::now() + PATIENCE;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::ExportCancelled.localized());
            }
            match self.try_to_replace(clip, request) {
                Err(EngineError::ClipBusy(_)) if Instant::now() < limit => {
                    std::thread::sleep(NEXT_TRY);
                }
                replaced => return replaced.map_err(|error| not_replaced(&error)),
            }
        }
    }

    fn try_to_replace(&self, clip: &Path, request: &ExportRequest) -> palaclips_engine::Result<()> {
        // A cut that waits for its turn was chosen on the original.
        let jobs = self.compress_jobs();
        let mut waiting = jobs.iter().filter(|job| !job.is_finished());
        if waiting.any(|job| Path::new(&job.source) == clip) {
            return Err(EngineError::ClipBusy(String::new()));
        }
        let stem = clip.file_stem().unwrap_or_default().to_string_lossy();
        let aside = clip.with_file_name(format!("{stem}_original.mp4"));
        let aside = unique_path(&aside, |_| false);
        let replaced = self.with_library(|library| {
            let known = library.clip(clip)?.ok_or(EngineError::FileMissing)?;
            let keeps_mix = !request.mix && request.tracks.len() == known.tracks.len();
            let recycle = |path: &Path| self.shell.recycle_or_refuse(path);
            Ok(library.replace(clip, &request.output, &aside, keeps_mix, recycle))
        });
        replaced.unwrap_or_else(|error| Err(EngineError::Library(error.code.to_string())))
    }
}

fn not_replaced(error: &EngineError) -> Localized {
    tracing::warn!(%error, "original non remplacé");
    match error {
        EngineError::ClipBusy(_) => Localized::new("replace_in_use"),
        EngineError::Io(error) => {
            Localized::new("replace_failed").with("detail", error.to_string())
        }
        error => error.localized(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::compress::JobState;
    use crate::export::{ExportFinished, ExportInput};
    use crate::testing::TestApp;

    fn replaces(clip: &Path) -> ExportInput {
        ExportInput {
            path: text(clip),
            name: String::new(),
            replaces: true,
            start_secs: 0.0,
            end_secs: 0.5,
            precise: false,
            tracks: Vec::new(),
            gains: Vec::new(),
            mix: false,
            mix_title: String::new(),
        }
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn export(app: &TestApp, clip: &Path) -> ExportFinished {
        app.shell.clear();
        app.core.start_export(replaces(clip)).expect("export");
        app.shell
            .wait_for(|event| matches!(event, AppEvent::ExportFinished(_)));
        let finished = app
            .shell
            .events()
            .into_iter()
            .find_map(|event| match event {
                AppEvent::ExportFinished(finished) => Some(finished),
                _ => None,
            });
        finished.expect("finished")
    }

    fn with_a_clip(name: &str) -> (TestApp, PathBuf, Vec<u8>) {
        let app = TestApp::new(name);
        let clip = app.video_clip("clip");
        app.open_library();
        app.core
            .set_clip_favorite(&text(&clip), true)
            .expect("favorite");
        let before = std::fs::read(&clip).expect("clip");
        (app, clip, before)
    }

    fn code(finished: &ExportFinished) -> &str {
        finished.error.as_ref().map_or("", |error| error.code)
    }

    #[test]
    fn an_export_that_replaces_its_clip_keeps_its_name_and_its_favorite() {
        let (app, clip, before) = with_a_clip("replace-original");
        let finished = export(&app, &clip);
        assert_eq!(finished.path, Some(text(&clip)), "{:?}", finished.error);
        let shown = app.core.get_clip(&text(&clip)).expect("clip");
        assert!(shown.favorite && shown.duration_secs < 0.8);
        assert_ne!(std::fs::read(&clip).expect("clip"), before);
        assert_eq!(
            app.shell.recycled(),
            [clip.with_file_name("clip_original.mp4")]
        );
        assert_eq!(
            app.core.list_clips(&Default::default()).expect("all").len(),
            1
        );
        let events = app.shell.events();
        let told = |event: &AppEvent| matches!(event, AppEvent::ExportReplaces(path) if *path == text(&clip));
        assert!(events.iter().any(told), "the player has to let go of it");
    }

    #[test]
    fn a_clip_that_cannot_be_recycled_stays_and_the_extract_is_kept() {
        let (app, clip, before) = with_a_clip("replace-refused");
        app.shell.refuse_recycle();
        let finished = export(&app, &clip);
        assert_eq!(code(&finished), "replace_no_bin");
        assert_eq!(std::fs::read(&clip).expect("clip"), before);
        assert!(app.core.get_clip(&text(&clip)).expect("clip").favorite);
        let extract = clip.with_file_name("clip_extrait.mp4");
        assert_eq!(finished.path, Some(text(&extract)));
        assert!(app.core.get_clip(&text(&extract)).is_ok());
    }

    #[test]
    fn a_clip_that_waits_to_be_compressed_is_not_replaced() {
        let (app, clip, before) = with_a_clip("replace-queued");
        app.held_job(&text(&clip), JobState::Queued);
        let finished = export(&app, &clip);
        assert_eq!(code(&finished), "replace_in_use");
        assert_eq!(std::fs::read(&clip).expect("clip"), before);
    }

    #[test]
    fn a_replacement_cancelled_while_the_clip_is_held_leaves_only_the_clip() {
        let (app, clip, before) = with_a_clip("replace-cancelled");
        app.held_job(&text(&clip), JobState::Queued);
        let id = app.core.start_export(replaces(&clip)).expect("export");
        app.shell
            .wait_for(|event| matches!(event, AppEvent::ExportReplaces(_)));
        app.core.cancel_export(id);
        app.shell
            .wait_for(|event| matches!(event, AppEvent::ExportFinished(_)));
        assert_eq!(std::fs::read(&clip).expect("clip"), before);
        let folder = std::fs::read_dir(clip.parent().expect("folder")).expect("folder");
        assert_eq!(folder.count(), 1);
    }
}

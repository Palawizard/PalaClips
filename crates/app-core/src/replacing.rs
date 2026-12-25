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
            match self.try_to_replace(clip, request)? {
                Err(EngineError::ClipBusy(_)) if Instant::now() < limit => {
                    std::thread::sleep(NEXT_TRY);
                }
                Ok(()) => {
                    self.forget_tries_on(clip);
                    return Ok(());
                }
                Err(error) => return Err(not_replaced(&error, request)),
            }
        }
    }

    fn try_to_replace(
        &self,
        clip: &Path,
        request: &ExportRequest,
    ) -> Result<palaclips_engine::Result<()>, Localized> {
        // A cut that waits for its turn was chosen on the original.
        let jobs = self.compress_jobs();
        let mut waiting = jobs.iter().filter(|job| !job.is_finished());
        if waiting.any(|job| Path::new(&job.source) == clip) {
            return Ok(Err(EngineError::ClipBusy(String::new())));
        }
        let stem = clip.file_stem().unwrap_or_default().to_string_lossy();
        let aside = clip.with_file_name(format!("{stem}_original.mp4"));
        let aside = unique_path(&aside, |_| false);
        self.with_library(|library| {
            let known = library.clip(clip)?.ok_or(EngineError::FileMissing)?;
            let keeps_mix = !request.mix && request.tracks.len() == known.tracks.len();
            let recycle = |path: &Path| self.shell.recycle_or_refuse(path);
            Ok(library.replace(clip, &request.output, &aside, keeps_mix, recycle))
        })
    }
}

fn not_replaced(error: &EngineError, request: &ExportRequest) -> Localized {
    let (clip, extract) = (request.source.display(), request.output.display());
    tracing::warn!(%error, %clip, %extract, "original non remplacé");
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
        ended(app)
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

    fn hold(clip: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ_AND_WRITE: u32 = 3;
        let mut options = std::fs::OpenOptions::new();
        options.read(true).share_mode(SHARE_READ_AND_WRITE);
        options.open(clip).expect("held")
    }

    fn asked_to_let_go(event: &AppEvent) -> bool {
        matches!(event, AppEvent::ExportReplaces(_))
    }

    fn ended(app: &TestApp) -> ExportFinished {
        let ended = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
        app.shell.wait_for(ended);
        let events = app.shell.events().into_iter();
        let mut ended = events.filter_map(|event| match event {
            AppEvent::ExportFinished(finished) => Some(finished),
            _ => None,
        });
        ended.next().expect("finished")
    }

    #[test]
    fn a_clip_is_replaced_once_whoever_plays_it_lets_go() {
        let (app, clip, before) = with_a_clip("replace-let-go");
        let playing = hold(&clip);
        app.core.start_export(replaces(&clip)).expect("export");
        app.shell.wait_for(asked_to_let_go);
        std::thread::sleep(NEXT_TRY * 2);
        assert_eq!(std::fs::read(&clip).expect("clip"), before);
        drop(playing);
        let finished = ended(&app);
        assert!(finished.replaced(), "{:?}", finished.error);
        assert_ne!(std::fs::read(&clip).expect("clip"), before);
    }

    #[test]
    fn a_library_that_fails_says_its_own_reason() {
        let (app, clip, before) = with_a_clip("replace-library");
        let playing = hold(&clip);
        app.core.start_export(replaces(&clip)).expect("export");
        app.shell.wait_for(asked_to_let_go);
        app.break_library();
        drop(playing);
        let error = ended(&app).error.expect("refused");
        assert_eq!(error.code, "library_failed");
        assert!(
            error.params["detail"]
                .as_str()
                .expect("why")
                .contains("clips")
        );
        assert_eq!(std::fs::read(&clip).expect("clip"), before);
    }

    #[test]
    fn an_extract_with_a_part_missing_does_not_replace_its_clip() {
        let (app, clip, before) = with_a_clip("replace-incomplete");
        app.shell.clear();
        let longer = ExportInput {
            end_secs: 30.0,
            ..replaces(&clip)
        };
        app.core.start_export(longer).expect("export");
        let finished = ended(&app);
        assert_eq!(code(&finished), "replace_incomplete");
        assert_eq!(finished.warnings[0].code, "export_shorter");
        let extract = clip.with_file_name("clip_extrait.mp4");
        assert_eq!(finished.path, Some(text(&extract)));
        assert_eq!(std::fs::read(&clip).expect("clip"), before);
        assert!(!app.shell.events().iter().any(asked_to_let_go));
    }

    #[test]
    fn an_export_that_fails_never_touches_the_clip_it_would_replace() {
        let (app, clip, before) = with_a_clip("replace-failed");
        app.shell.clear();
        let backwards = ExportInput {
            start_secs: 50.0,
            end_secs: 40.0,
            ..replaces(&clip)
        };
        app.core.start_export(backwards).expect("export");
        assert!(ended(&app).failure().is_some());
        assert_eq!(std::fs::read(&clip).expect("clip"), before);
        assert!(!app.shell.events().iter().any(asked_to_let_go));
    }

    #[test]
    fn a_compression_that_failed_is_not_tried_again_on_the_extract() {
        let (app, clip, _) = with_a_clip("replace-retry");
        let error = Localized::new("over_target");
        app.held_job(&text(&clip), JobState::Failed { error });
        app.held_job(&text(&clip), JobState::Cancelled);
        app.held_job("another.mp4", JobState::Cancelled);
        assert!(export(&app, &clip).replaced());
        let left = app.core.compress_jobs();
        let left: Vec<_> = left.iter().map(|job| job.source.as_str()).collect();
        assert_eq!(left, ["another.mp4"]);
    }
}

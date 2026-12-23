use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use palaclips_engine::EngineError;
use palaclips_engine::config::quota_bytes;
use palaclips_engine::events::{Localized, Severity};
use palaclips_engine::library::{Clip, ClipQuery, Library, QuotaOutcome, log_unseen, watch};
use serde::Serialize;

use crate::shell::AppEvent;
use crate::status::{AppStatus, alert};
use crate::{AppCore, internal_error};

const LIBRARY_LOADING: &str = "library_loading";
const FOLDER_UNREACHABLE: &str = "clips_folder_unreachable";
const INDEX_UNREADABLE: &str = "library_unreadable";
const LIBRARY_ALERTS: [&str; 3] = ["library_failed", INDEX_UNREADABLE, FOLDER_UNREACHABLE];
const QUOTA_NOT_MET: &str = "quota_not_met";
const QUOTA_NOT_APPLIED: &str = "quota_not_applied";
pub(crate) const QUOTA_TURNED_OFF: &str = "quota_turned_off";
const FOLDER_CHECK_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub(crate) enum LibraryState {
    #[default]
    Loading,
    Ready(PathBuf),
    Failed(Localized),
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryChange {
    pub removed: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct QuotaPreview {
    pub total_bytes: u64,
    pub deleted: Vec<Clip>,
}

#[derive(Debug)]
pub(crate) struct PreviewedQuota {
    root: PathBuf,
    quota_gb: u32,
    counted_ms: u64,
    shown: HashSet<String>,
}

pub(crate) fn folder_unreachable(root: &Path) -> Localized {
    Localized::new(FOLDER_UNREACHABLE).with("dir", root.display().to_string())
}

impl AppCore {
    pub fn start_library(self: &Arc<Self>) {
        self.watch_library(FOLDER_CHECK_EVERY);
    }

    fn watch_library(self: &Arc<Self>, every: Duration) {
        let core = self.clone();
        self.in_library_thread(move || {
            core.reload_library();
            let app = Arc::downgrade(&core);
            drop(core);
            loop {
                std::thread::sleep(every);
                let Some(core) = app.upgrade() else { return };
                core.check_clips_folder();
            }
        });
    }

    pub(crate) fn reload_library_in_background(self: &Arc<Self>) {
        let core = self.clone();
        self.in_library_thread(move || core.reload_library());
    }

    fn in_library_thread(&self, work: impl FnOnce() + Send + 'static) {
        let spawned = std::thread::Builder::new()
            .name("palaclips-library".into())
            .spawn(work);
        if let Err(error) = spawned {
            tracing::warn!(%error, "bibliothèque des clips non démarrée");
            let root = self.clips_root().ok();
            self.library_unavailable(root.as_deref(), EngineError::from(error).localized());
        }
    }

    fn library_state(&self) -> LibraryState {
        self.library_state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default()
    }

    pub(crate) fn library_is_ready(&self) -> bool {
        matches!(self.library_state(), LibraryState::Ready(_))
    }

    fn set_library_state(&self, state: LibraryState) {
        if let Ok(mut current) = self.library_state.lock() {
            *current = state;
        }
    }

    pub(crate) fn check_clips_folder(self: &Arc<Self>) {
        match self.library_state() {
            LibraryState::Ready(root) if !root.is_dir() => {
                tracing::warn!(root = %root.display(), "dossier des clips disparu");
                self.library_unavailable(Some(&root), folder_unreachable(&root));
            }
            LibraryState::Failed(_) if self.clips_root().is_ok_and(|root| root.is_dir()) => {
                self.reload_library();
            }
            _ => {}
        }
    }

    pub(crate) fn check_folder(&self, root: &Path) -> Result<(), Localized> {
        let one_clip = ClipQuery {
            limit: Some(1),
            ..ClipQuery::default()
        };
        let lost = !root.is_dir()
            && self
                .with_library(|library| library.query(&one_clip))
                .is_ok_and(|clips| !clips.is_empty());
        if lost {
            return Err(folder_unreachable(root));
        }
        Ok(())
    }

    pub(crate) fn emit_library(&self, removed: &[PathBuf]) {
        let removed = removed
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        self.shell
            .emit(&AppEvent::LibraryChanged(LibraryChange { removed }));
    }

    pub(crate) fn with_library<T>(
        &self,
        action: impl FnOnce(&mut Library) -> palaclips_engine::Result<T>,
    ) -> Result<T, Localized> {
        let mut library = self.library.lock().map_err(|_| internal_error())?;
        let library = library.as_mut().ok_or_else(|| match self.library_state() {
            LibraryState::Failed(error) => error,
            _ => Localized::new(LIBRARY_LOADING),
        })?;
        Ok(action(library)?)
    }

    pub(crate) fn reload_library(self: &Arc<Self>) {
        let root = self.clips_root().ok();
        if let Err(error) = self.open_library() {
            self.library_unavailable(root.as_deref(), error);
        }
    }

    fn library_unavailable(&self, root: Option<&Path>, error: Localized) {
        if self.clips_root().ok().as_deref() != root {
            return;
        }
        let error = if LIBRARY_ALERTS.contains(&error.code) {
            error
        } else {
            let detail = error.params.get("detail").cloned();
            Localized::new("library_failed")
                .with("detail", detail.unwrap_or_else(|| error.code.into()))
        };
        if matches!(self.library_state(), LibraryState::Failed(known) if known == error) {
            return;
        }
        tracing::warn!(%error, "bibliothèque des clips indisponible");
        self.set_library_state(LibraryState::Failed(error.clone()));
        for code in LIBRARY_ALERTS {
            if code != error.code {
                self.clear_alert(code);
            }
        }
        self.publish(alert(Severity::Warning, error));
        self.emit_library(&[]);
    }

    pub(crate) fn open_library(self: &Arc<Self>) -> Result<(), Localized> {
        let _opening = self.library_opening.lock().map_err(|_| internal_error())?;
        let root = self.clips_root()?;
        {
            let mut library = self.library.lock().map_err(|_| internal_error())?;
            match library.as_mut() {
                Some(library) => library.set_root(root.clone()),
                None => {
                    *library = Some(
                        Library::open(
                            &self.paths.library_db()?,
                            root.clone(),
                            self.paths.thumbnails()?,
                            self.paths.recordings(),
                        )
                        .map_err(|error| {
                            Localized::new(INDEX_UNREADABLE).with("detail", error.to_string())
                        })?,
                    )
                }
            }
        }
        let report = self.with_library(Library::sync).map_err(|error| {
            if root.is_dir() {
                return error;
            }
            tracing::warn!(%error, "dossier des clips inaccessible");
            folder_unreachable(&root)
        })?;
        tracing::info!(?report, root = %root.display(), "bibliothèque des clips synchronisée");
        let deleted = self.enforce_quota();
        self.emit_library(&deleted);
        let watcher = Arc::downgrade(self);
        let watching = watch(&root, move |paths| {
            if let Some(core) = watcher.upgrade() {
                core.library_changed(&paths);
            }
        })?;
        if let Ok(mut current) = self.library_watch.lock() {
            *current = Some(watching);
        }
        self.set_library_state(LibraryState::Ready(root));
        for code in LIBRARY_ALERTS {
            self.clear_alert(code);
        }
        Ok(())
    }

    pub(crate) fn library_changed(&self, paths: &[PathBuf]) {
        let Err(error) = self.index_changes(paths) else {
            return;
        };
        tracing::warn!(%error, "bibliothèque des clips non mise à jour");
        // Marked as failed, it is loaded again by the next check of the folder.
        if let LibraryState::Ready(root) = self.library_state() {
            let error = if root.is_dir() {
                error
            } else {
                folder_unreachable(&root)
            };
            self.library_unavailable(Some(&root), error);
        }
    }

    pub(crate) fn index_changes(&self, paths: &[PathBuf]) -> Result<(), Localized> {
        let mut removed = self.with_library(|library| {
            library.apply_changes(paths)?;
            let mut gone = Vec::new();
            for path in paths {
                if !path.exists() && !library.contains(path)? {
                    gone.push(path.clone());
                }
            }
            Ok(gone)
        })?;
        removed.extend(self.enforce_quota());
        self.emit_library(&removed);
        Ok(())
    }

    // It lasts, and it is met again at each change of the library: an alert that was closed would come back each time.
    fn warn_once(&self, text: Localized) {
        let said = |status: AppStatus| status.alerts.iter().any(|alert| alert.text == text);
        if !self.status().is_ok_and(said) {
            self.publish(alert(Severity::Warning, text));
        }
    }

    fn enforce_quota(&self) -> Vec<PathBuf> {
        if self.config().storage.quota_gb.is_none() {
            self.clear_alert(QUOTA_NOT_MET);
            self.clear_alert(QUOTA_NOT_APPLIED);
            return Vec::new();
        }
        let QuotaOutcome { deleted, refused } = match self.apply_the_quota() {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!(%error, "quota non appliqué");
                let text = Localized::new(QUOTA_NOT_APPLIED).with("reason", error);
                self.warn_once(text);
                return Vec::new();
            }
        };
        self.clear_alert(QUOTA_NOT_APPLIED);
        let report = |code, clips: &[Clip]| {
            let size_mb = clips.iter().map(|clip| clip.size_bytes).sum::<u64>() / 1_000_000;
            Localized::new(code)
                .with("count", clips.len())
                .with("size_mb", size_mb)
        };
        if refused.is_empty() {
            self.clear_alert(QUOTA_NOT_MET);
        } else {
            self.warn_once(report(QUOTA_NOT_MET, &refused));
        }
        if !deleted.is_empty() {
            self.publish(alert(Severity::Info, report("quota_deleted", &deleted)));
        }
        deleted
            .into_iter()
            .map(|clip| PathBuf::from(clip.path))
            .collect()
    }

    fn apply_the_quota(&self) -> Result<QuotaOutcome, Localized> {
        let (outcome, agreed) = self.with_library(|library| {
            // Read once the library is held: its folder may have changed while waiting for it.
            let (quota_gb, agreed_ms) = self.read(|settings| {
                let here = settings.quota_folder.as_deref() == Some(library.root());
                let agreed_ms = here.then_some(settings.quota_agreed_ms);
                (settings.engine.storage.quota_gb, agreed_ms)
            });
            let Some(quota_gb) = quota_gb else {
                return Ok((Some(QuotaOutcome::default()), None));
            };
            let quota = quota_bytes(quota_gb);
            if let Some(agreed_ms) = agreed_ms {
                return Ok((library.apply_quota(quota, agreed_ms)?, None));
            }
            let filling = library.is_being_filled()?;
            let plan = library.plan_quota(quota)?;
            let nothing = plan.deleted.is_empty().then(QuotaOutcome::default);
            if filling && nothing.is_some() {
                tracing::info!("clip en cours d'écriture, quota pas encore appliqué");
                return Ok((nothing, None));
            }
            log_unseen(
                &plan.deleted,
                "clips à supprimer sans accord dans ce dossier",
            );
            Ok((
                nothing,
                Some((library.root().to_path_buf(), plan.counted_ms)),
            ))
        })?;
        let Some(outcome) = outcome else {
            self.turn_the_quota_off()?;
            return Ok(QuotaOutcome::default());
        };
        if let Some((root, counted_ms)) = agreed {
            self.update(|settings| {
                settings.quota_folder = Some(root);
                settings.quota_agreed_ms = counted_ms;
            })?;
        }
        Ok(outcome)
    }

    // Nobody agreed to what it would delete.
    fn turn_the_quota_off(&self) -> Result<(), Localized> {
        let mut quota_gb = None;
        self.update(|settings| quota_gb = settings.engine.storage.quota_gb.take())?;
        if let Some(quota_gb) = quota_gb {
            tracing::warn!(
                quota_gb,
                "quota désactivé, des clips n'avaient pas été comptés"
            );
            let text = Localized::new(QUOTA_TURNED_OFF).with("quota_gb", quota_gb);
            self.publish(alert(Severity::Warning, text));
        }
        Ok(())
    }

    pub(crate) fn agreed_by_preview(&self, quota_gb: Option<u32>) -> Option<(PathBuf, u64)> {
        let previewed = self.previewed_quota.lock().ok()?.take()?;
        if Some(previewed.quota_gb) != quota_gb {
            return None;
        }
        // A clip saved since the preview may leave more of the older ones over the quota.
        let quota = quota_bytes(previewed.quota_gb);
        let plan = self.with_library(|library| library.plan_quota(quota));
        let mut due = plan
            .inspect_err(|error| tracing::warn!(%error, "quota accepté non vérifié"))
            .ok()?
            .deleted;
        due.retain(|clip| !previewed.shown.contains(&clip.path));
        log_unseen(&due, "clips à supprimer absents de l'aperçu du quota");
        due.is_empty()
            .then_some((previewed.root, previewed.counted_ms))
    }

    pub fn quota_preview(&self, quota_gb: u32) -> Result<QuotaPreview, Localized> {
        self.check_folder(&self.clips_root()?)?;
        let (plan, root) = self.with_library(|library| {
            let plan = library.plan_quota(quota_bytes(quota_gb))?;
            Ok((plan, library.root().to_path_buf()))
        })?;
        let mut previewed = self.previewed_quota.lock().map_err(|_| internal_error())?;
        *previewed = Some(PreviewedQuota {
            root,
            quota_gb,
            counted_ms: plan.counted_ms,
            shown: plan.deleted.iter().map(|clip| clip.path.clone()).collect(),
        });
        Ok(QuotaPreview {
            total_bytes: plan.total_bytes,
            deleted: plan.deleted,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use palaclips_engine::events::EngineEvent;

    use super::*;
    use crate::testing::{TestApp, wait_until};

    // A quota already agreed to, that keeps nothing.
    fn delete_all(app: &TestApp) {
        app.core
            .update(|settings| {
                settings.engine.storage.quota_gb = Some(0);
                settings.quota_folder = Some(app.clips_dir());
            })
            .expect("quota");
    }

    fn code<T: std::fmt::Debug>(result: Result<T, Localized>) -> String {
        result.expect_err("refused").code.to_string()
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_clips_folder_out_of_reach_is_reported_and_its_clips_are_kept() {
        let app = TestApp::new("folder-out-of-reach");
        let clip = app.clip("kept");
        app.core.open_library().expect("library");
        let root = app.core.clips_root().expect("root");
        let away = app.dir.join("away");
        app.stop_watching();
        std::fs::rename(&root, &away).expect("move away");
        std::fs::write(&root, b"").expect("block the folder");
        app.shell.clear();

        app.core.reload_library();

        let events = app.shell.events();
        assert!(events.iter().any(|event| matches!(
            event,
            AppEvent::Engine(EngineEvent::Alert { text, .. }) if text.code == "clips_folder_unreachable"
        )));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, AppEvent::LibraryChanged(_)))
        );
        assert_eq!(
            code(app.core.get_clip(&text(&clip))),
            "clips_folder_unreachable"
        );
        assert_eq!(
            code(app.core.compress_probe(&text(&clip))),
            "clips_folder_unreachable"
        );
        assert!(app.shell.removed_clips().is_empty());

        std::fs::remove_file(&root).expect("unblock");
        std::fs::rename(&away, &root).expect("move back");
        app.core.reload_library();
        assert!(app.core.status().expect("status").alerts.is_empty());
        app.core.get_clip(&text(&clip)).expect("clip");
    }

    #[test]
    fn a_folder_that_disappears_is_announced_and_comes_back_by_itself() {
        let app = TestApp::new("folder-comes-back");
        let clip = app.clip("back");
        app.core.open_library().expect("library");
        app.core.check_clips_folder();
        assert!(app.core.status().expect("status").alerts.is_empty());

        app.lose_clips_dir();
        app.core.check_clips_folder();
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts[0].text.code, "clips_folder_unreachable");
        app.shell.clear();
        app.core.check_clips_folder();
        assert!(app.shell.events().is_empty());

        app.find_clips_dir();
        app.core.check_clips_folder();
        assert!(app.core.status().expect("status").alerts.is_empty());
        app.core.get_clip(&text(&clip)).expect("clip");
        assert!(app.core.library_watch.lock().expect("watch").is_some());
    }

    #[test]
    fn a_quota_is_not_previewed_while_the_clips_are_out_of_reach() {
        let app = TestApp::new("quota-out-of-reach");
        app.clip("away");
        app.core.open_library().expect("library");
        app.lose_clips_dir();
        assert_eq!(code(app.core.quota_preview(0)), "clips_folder_unreachable");
        app.find_clips_dir();
        let preview = app.core.quota_preview(0).expect("preview");
        assert_eq!(preview.deleted.len(), 1);
    }

    #[test]
    fn the_folder_is_checked_again_and_again_until_the_app_leaves() {
        let app = TestApp::new("folder-checked");
        app.clip("checked");
        app.core.watch_library(Duration::from_millis(10));
        let alerts = || app.core.status().expect("status").alerts;
        wait_until(|| app.core.library_is_ready());
        app.lose_clips_dir();
        wait_until(|| alerts().len() == 1);
        assert_eq!(alerts()[0].text.code, "clips_folder_unreachable");
        app.find_clips_dir();
        wait_until(|| alerts().is_empty());
        let core = Arc::downgrade(&app.core);
        drop(app);
        wait_until(|| core.strong_count() == 0);
    }

    #[test]
    fn a_change_that_cannot_be_read_is_announced_and_has_the_library_loaded_again() {
        let app = TestApp::new("change-unread");
        let clip = app.clip("changed");
        app.core.open_library().expect("library");
        app.stop_watching();
        let codes = || -> Vec<&str> {
            let status = app.core.status().expect("status");
            status.alerts.iter().map(|alert| alert.text.code).collect()
        };
        app.break_library();
        app.core.library_changed(std::slice::from_ref(&clip));
        assert_eq!(codes(), ["library_failed"]);
        assert!(!app.core.library_is_ready());
        app.core.check_clips_folder();
        assert_eq!(codes(), ["library_failed"]);
        *app.core.library.lock().expect("library") = None;
        std::fs::remove_file(app.dir.join("library.db")).expect("remove the index");
        app.core.check_clips_folder();
        assert!(codes().is_empty());
        app.core.get_clip(&text(&clip)).expect("clip");
    }

    #[test]
    fn a_folder_left_for_another_one_raises_no_alert() {
        let app = TestApp::new("folder-left");
        let error = || folder_unreachable(Path::new("old"));
        app.core
            .library_unavailable(Some(Path::new("old")), error());
        assert!(app.shell.events().is_empty());
        app.core
            .library_unavailable(Some(&app.clips_dir()), error());
        assert_eq!(app.core.status().expect("status").alerts.len(), 1);
    }

    #[test]
    fn a_library_that_does_not_load_is_reported_until_it_does() {
        let app = TestApp::new("library-failed");
        let alerts = || -> Vec<&str> {
            let status = app.core.status().expect("status");
            status.alerts.iter().map(|alert| alert.text.code).collect()
        };
        let db = app.dir.join("library.db");
        std::fs::write(&db, "not a database, only some text".repeat(100)).expect("write");
        app.core.reload_library();
        assert_eq!(alerts(), ["library_unreadable"]);
        assert_eq!(
            code(app.core.list_clips(&ClipQuery::default())),
            "library_unreadable"
        );
        assert!(
            app.shell
                .events()
                .iter()
                .any(|event| matches!(event, AppEvent::LibraryChanged(_)))
        );

        std::fs::remove_file(&db).expect("remove");
        app.core.reload_library();
        assert!(alerts().is_empty());

        let refused = palaclips_engine::EngineError::Io(std::io::Error::other("refused"));
        app.core
            .library_unavailable(Some(&app.clips_dir()), refused.localized());
        assert_eq!(alerts(), ["library_failed"]);
        app.shell.clear();
        app.core
            .library_unavailable(Some(&app.clips_dir()), refused.localized());
        assert!(app.shell.events().is_empty());
        app.core
            .library_unavailable(Some(&app.clips_dir()), folder_unreachable(&app.clips_dir()));
        assert_eq!(alerts(), ["clips_folder_unreachable"]);
        app.core
            .library_unavailable(Some(&app.clips_dir()), refused.localized());
        app.core.check_clips_folder();
        assert!(alerts().is_empty());
        assert!(app.core.library_is_ready());
    }

    #[test]
    fn a_clip_copied_into_the_folder_shows_up_by_itself() {
        let app = TestApp::new("watched");
        app.core.open_library().expect("library");
        app.shell.clear();
        let clip = text(&app.video_clip("copied"));
        app.shell.wait_for(|event| {
            matches!(event, AppEvent::LibraryChanged(_))
                && app
                    .core
                    .list_clips(&ClipQuery::default())
                    .is_ok_and(|clips| clips.iter().any(|known| known.path == clip))
        });
    }

    #[test]
    fn a_recording_in_progress_is_not_listed() {
        let app = TestApp::new("recording-in-progress");
        let clip = app.clip("in-progress");
        let journal = app.core.paths.recordings().expect("journal");
        journal.add(&clip).expect("add");
        app.core.open_library().expect("library");
        let listed = app.core.list_clips(&ClipQuery::default());
        assert!(listed.expect("clips").is_empty());
    }

    #[test]
    fn a_quota_that_cannot_be_met_is_announced_until_it_is() {
        let app = TestApp::new("quota-not-met");
        let clip = app.clip("locked");
        app.core.open_library().expect("library");
        app.stop_watching();
        delete_all(&app);
        let open = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&clip)
            .expect("lock");
        app.core.library_changed(&[]);
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].text.code, "quota_not_met");
        assert_eq!(alerts[0].text.params["count"], 1);
        app.core.library_changed(&[]);
        let again = app.core.status().expect("status").alerts;
        assert_eq!(again[0].raised, alerts[0].raised, "said once");
        drop(open);
        app.core.library_changed(&[]);
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].text.code, "quota_deleted");
    }

    #[test]
    fn a_quota_that_cannot_be_applied_is_announced_until_it_is() {
        let app = TestApp::new("quota-not-applied");
        let clip = app.clip("kept");
        app.core.open_library().expect("library");
        app.stop_watching();
        delete_all(&app);
        let codes = || -> Vec<&str> {
            let status = app.core.status().expect("status");
            status.alerts.iter().map(|alert| alert.text.code).collect()
        };
        let journal = app.dir.join("recordings.json");
        std::fs::create_dir(&journal).expect("block the journal");
        app.core.library_changed(&[]);
        assert_eq!(codes(), ["quota_not_applied"]);
        assert!(clip.exists());
        std::fs::remove_dir(&journal).expect("unblock");
        app.core.library_changed(&[]);
        assert_eq!(codes(), ["quota_deleted"]);
    }

    #[test]
    fn going_over_the_quota_deletes_clips_and_says_so() {
        let app = TestApp::new("quota");
        let favorite = app.clip("favorite");
        let old = app.clip("old");
        app.core.open_library().expect("library");
        app.stop_watching();
        app.core
            .set_clip_favorite(&text(&favorite), true)
            .expect("favorite");
        let preview = app.core.quota_preview(0).expect("preview");
        assert_eq!(preview.deleted.len(), 1);
        assert!(old.exists());
        app.shell.clear();
        delete_all(&app);
        app.core.library_changed(&[]);
        assert!(favorite.exists() && !old.exists());
        assert_eq!(app.shell.removed_clips(), [text(&old)]);
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts[0].text.code, "quota_deleted");
        assert_eq!(alerts[0].text.params["count"], 1);
    }

    fn aged_clip(app: &TestApp, name: &str, days: u64) -> PathBuf {
        let clip = app.large_clip(name, 2_000_000_000);
        let date = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
        let file = std::fs::OpenOptions::new().write(true).open(&clip);
        file.expect("clip").set_modified(date).expect("date");
        clip
    }

    fn accept(app: &TestApp, quota_gb: u32) {
        app.core
            .set_config(serde_json::json!({ "storage": { "quota_gb": quota_gb } }))
            .expect("quota");
    }

    fn alerts(app: &TestApp) -> Vec<&'static str> {
        let alerts = app.core.status().expect("status").alerts;
        alerts.iter().map(|alert| alert.text.code).collect()
    }

    #[test]
    fn a_clip_saved_during_the_question_deletes_no_clip_that_was_not_shown() {
        let app = TestApp::with_engine("quota-saved-meanwhile");
        let [shown, not_shown] =
            [("shown", 2), ("not-shown", 1)].map(|(name, days)| aged_clip(&app, name, days));
        app.open_library();
        let preview = app.core.quota_preview(3).expect("preview");
        assert_eq!(preview.deleted.len(), 1);
        assert_eq!(preview.deleted[0].path, text(&shown));

        let saved = app.large_clip("saved-meanwhile", 2_000_000_000);
        app.core.library_changed(std::slice::from_ref(&saved));
        accept(&app, 3);
        assert!(shown.exists() && not_shown.exists() && saved.exists());
        assert_eq!(alerts(&app), ["quota_turned_off"]);

        let preview = app.core.quota_preview(3).expect("preview");
        assert_eq!(preview.deleted.len(), 2);
        accept(&app, 3);
        assert!(!shown.exists() && !not_shown.exists() && saved.exists());
        assert_eq!(alerts(&app), ["quota_deleted"]);
    }

    #[test]
    fn a_question_answered_with_fewer_clips_left_to_delete_is_still_agreed_to() {
        let app = TestApp::with_engine("quota-fewer-left");
        let [gone, shown, kept] = [("gone", 3), ("shown", 2), ("kept", 1)]
            .map(|(name, days)| aged_clip(&app, name, days));
        app.open_library();
        let preview = app.core.quota_preview(3).expect("preview");
        assert_eq!(preview.deleted.len(), 2);
        std::fs::remove_file(&gone).expect("remove");
        accept(&app, 3);
        assert!(!shown.exists() && kept.exists());
        assert_eq!(alerts(&app), ["quota_deleted"]);
    }

    #[test]
    fn a_folder_is_not_agreed_to_while_a_clip_is_still_copied_into_it() {
        let app = TestApp::new("quota-being-copied");
        let known = aged_clip(&app, "known", 1);
        let copied = app.large_clip("copied", 1_000_000);
        app.core
            .update(|settings| settings.engine.storage.quota_gb = Some(3))
            .expect("quota");
        let mut writer = std::fs::OpenOptions::new();
        let copying = writer
            .write(true)
            .share_mode(1)
            .open(&copied)
            .expect("copy");
        app.open_library();
        app.stop_watching();
        app.core.library_changed(&[]);
        copying.set_len(2_000_000_000).expect("length");
        drop(copying);
        app.core.library_changed(std::slice::from_ref(&copied));
        assert!(known.exists() && copied.exists());
        assert_eq!(alerts(&app), ["quota_turned_off"]);
    }
}

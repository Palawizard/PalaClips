use std::path::{Path, PathBuf};
use std::sync::Arc;

use palaclips_engine::config::{StorageSettings, buffer_folder_in};
use palaclips_engine::events::{EngineState, Localized};
use palaclips_engine::{diagnostic, paths};
use serde_json::json;

use crate::actions::Action;
use crate::view::config_patch::config_patch;
use crate::view::destination::Section;
use crate::view::settings::defaults::restored;
use crate::{AppCore, explorer, internal_error};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstLaunchChecks {
    pub windows_build: Option<u32>,
    pub windows_supported: bool,
    pub clips_dir_problem: Option<String>,
}

// Said between brackets: without the final stop of Windows, nor the number that std adds.
fn reason(error: &std::io::Error) -> String {
    let told = error.to_string();
    let told = told.split(" (os error").next().unwrap_or_default();
    told.trim_end_matches('.').to_owned()
}

pub fn check_writable_folder(dir: &Path) -> Result<(), Localized> {
    paths::check_writable(dir).map_err(|error| {
        tracing::warn!(%error, dir = %dir.display(), "folder refused");
        Localized::new("clips_dir_not_writable")
            .with("path", dir.display().to_string())
            .with("detail", reason(&error))
    })
}

// The folder of the segments may be there already, and refuse what the chosen one accepts.
pub fn check_buffer_folder(chosen: &Path) -> Result<(), Localized> {
    let own = buffer_folder_in(chosen);
    check_writable_folder(if own.exists() { &own } else { chosen })
}

pub fn diagnostic_file_name() -> String {
    format!("PalaClips-diagnostic-{}.zip", paths::local_timestamp())
}

pub fn diagnostic_failed(detail: impl std::fmt::Display) -> Localized {
    Localized::new("diagnostic_failed").with("detail", detail.to_string())
}

impl AppCore {
    pub fn first_launch_checks(&self) -> Result<FirstLaunchChecks, Localized> {
        let root = self.clips_root()?;
        let windows_build = diagnostic::windows_build();
        Ok(FirstLaunchChecks {
            windows_build,
            windows_supported: !diagnostic::windows_too_old(windows_build),
            clips_dir_problem: paths::check_writable(&root)
                .inspect_err(|error| {
                    tracing::warn!(%error, dir = %root.display(), "clips folder refused");
                })
                .err()
                .map(|error| reason(&error)),
        })
    }

    // The folder already kept when none was picked.
    pub fn check_clips_dir(&self, picked: Option<&Path>) -> Result<(), Localized> {
        let root = picked.map_or_else(|| self.clips_root(), |dir| Ok(dir.to_owned()))?;
        check_writable_folder(&root)
    }

    // Otherwise a folder that takes no file would only be found out by the first clip.
    pub fn move_clips_dir(self: &Arc<Self>, folder: &Path) -> Result<(), Localized> {
        self.check_clips_dir(Some(folder))?;
        self.set_config(json!({ "storage": { "clips_dir": folder } }))
            .map(|_| ())
    }

    pub(crate) fn check_default_clips_dir(&self, usual: &StorageSettings) -> Result<(), Localized> {
        if self.config().storage.clips_dir.is_none() {
            return Ok(());
        }
        check_writable_folder(&self.paths.clips_root(usual)?)
    }

    // The clips already saved stay where they are.
    pub fn restore_storage(self: &Arc<Self>) -> Result<(), Localized> {
        let saved = self.config();
        let restored = restored(Section::Storage, &saved);
        self.check_default_clips_dir(&restored.storage)?;
        let patch = config_patch(&saved, &restored).map_err(|_| internal_error())?;
        self.set_config(patch).map(|_| ())
    }

    pub fn finish_onboarding(&self) -> Result<(), Localized> {
        let first = self.onboarding_needed();
        self.update(|settings| settings.onboarded = true)?;
        if first {
            self.arm_after_the_first_launch();
        }
        Ok(())
    }

    // Its end could not be saved, and the page closes all the same.
    pub fn leave_the_first_launch_unsaved(&self) {
        if self.onboarding_needed() {
            self.arm_after_the_first_launch();
        }
    }

    fn arm_after_the_first_launch(&self) {
        // The engine that never started has its own alert.
        let waits = self.engine().is_ok() && self.state() == EngineState::Idle;
        if waits
            && self.config().replay.arm_on_startup
            && let Err(error) = self.run(Action::Arm)
        {
            tracing::warn!(%error, "replay not armed after the first launch");
            self.keep_failure(error.localized());
        }
    }

    pub fn export_diagnostic(&self, path: PathBuf) -> Result<Option<String>, Localized> {
        let written = self.paths.settings().and_then(|settings| {
            let entries = diagnostic::entries(&settings, &self.paths.logs()?);
            diagnostic::write_archive(&path, &entries)
        });
        written.map_err(diagnostic_failed)?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        *self.last_diagnostic.lock().map_err(|_| internal_error())? = Some(path);
        Ok(name)
    }

    pub fn open_diagnostic(&self) -> Result<(), Localized> {
        let path = self
            .last_diagnostic
            .lock()
            .map_err(|_| internal_error())?
            .clone()
            .ok_or_else(internal_error)?;
        explorer::open(&path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Scratch, TestApp};

    #[test]
    fn a_clips_folder_is_created_and_left_empty_by_the_write_check() {
        let scratch = Scratch::new("write-check");
        let dir = scratch.join("new").join("clips");
        paths::check_writable(&dir).expect("writable");
        assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 0);
    }

    #[test]
    fn a_file_in_place_of_the_clips_folder_is_not_writable() {
        let scratch = Scratch::new("write-check-file");
        let file = scratch.join("clips");
        std::fs::write(&file, b"").expect("write");
        assert!(paths::check_writable(&file).is_err());
    }

    #[test]
    fn the_first_launch_says_whether_windows_and_the_folder_will_do() {
        let app = TestApp::new("first-launch-checks");
        let checks = app.core.first_launch_checks().expect("checks");
        let recent = checks.windows_build.is_none_or(|build| build >= 20_348);
        assert_eq!(checks.windows_supported, recent);
        assert_eq!(checks.clips_dir_problem, None);
        let file = app.dir.join("file");
        std::fs::write(&file, b"").expect("write");
        let saved = app
            .core
            .update(|settings| settings.engine.storage.clips_dir = Some(file));
        saved.expect("settings");
        let checks = app.core.first_launch_checks().expect("checks");
        assert_plain(&checks.clips_dir_problem.expect("problem"));
    }

    #[test]
    fn the_storage_goes_back_to_its_defaults_without_the_rest() {
        let app = TestApp::with_engine("storage-defaults");
        let changed = app.core.set_config(json!({
            "storage": { "quota_gb": 500, "game_names": { "a.exe": "A" } },
            "replay": { "duration_secs": 120 },
        }));
        changed.expect("changed");
        app.core.restore_storage().expect("restored");
        let config = app.core.config();
        assert_eq!(config.storage, Default::default());
        assert_eq!(config.replay.duration_secs, 120);
        let root = app.core.clips_root().expect("folder");
        assert!(root.starts_with(&*app.dir), "{}", root.display());
    }

    #[test]
    fn a_default_folder_that_takes_no_file_keeps_the_storage_as_it_is() {
        let app = TestApp::with_engine("storage-defaults-refused");
        std::fs::write(app.dir.join("default-clips"), b"").expect("file");
        let before = app.core.config().storage;
        let refused = app.core.restore_storage().expect_err("refused");
        assert_eq!(refused.code, "clips_dir_not_writable");
        assert_eq!(app.core.config().storage, before);
    }

    #[test]
    fn a_refusal_of_windows_is_told_without_its_number() {
        const ACCESS_DENIED: i32 = 5;
        let error = std::io::Error::from_raw_os_error(ACCESS_DENIED);
        let told = reason(&error);
        assert!(error.to_string().starts_with(&told));
        assert_plain(&told);
    }

    fn assert_plain(told: &str) {
        assert!(!told.is_empty() && !told.contains("os error"), "{told}");
        assert!(!told.ends_with('.'), "{told}");
    }

    #[test]
    fn a_diagnostic_holds_the_settings_and_the_journals_of_the_app() {
        let app = TestApp::new("diagnostic-of-the-app");
        let logs = app.dir.join("logs");
        std::fs::create_dir_all(&logs).expect("folder");
        std::fs::write(logs.join("marker.log"), "started").expect("journal");
        let out = app.dir.join("diagnostic.zip");
        app.core.export_diagnostic(out.clone()).expect("export");
        let archive = std::fs::read(&out).expect("archive");
        let holds = |name: &str| {
            let mut places = archive.windows(name.len());
            places.any(|place| place == name.as_bytes())
        };
        assert!(holds("logs/marker.log") && holds("settings.json"));
    }

    #[test]
    fn the_folder_that_is_checked_is_the_picked_one_or_else_the_kept_one() {
        let app = TestApp::new("clips-dir-check");
        let file = app.dir.join("file");
        std::fs::write(&file, b"").expect("write");
        app.core.check_clips_dir(None).expect("writable");
        let refused = app.core.check_clips_dir(Some(&file)).expect_err("a file");
        assert_eq!(refused.code, "clips_dir_not_writable");
        assert_eq!(refused.params["path"], file.display().to_string());
        assert_plain(refused.params["detail"].as_str().expect("detail"));
        let saved = app
            .core
            .update(|settings| settings.engine.storage.clips_dir = Some(file));
        saved.expect("settings");
        assert!(app.core.check_clips_dir(None).is_err());
        app.core.check_clips_dir(Some(&app.dir)).expect("writable");
    }

    #[test]
    fn the_clips_folder_only_moves_where_files_can_be_written() {
        let app = TestApp::with_engine("clips-dir-move");
        let root = || app.core.clips_root().expect("root");
        let before = root();
        let file = app.dir.join("file");
        std::fs::write(&file, b"").expect("write");
        let refused = app.core.move_clips_dir(&file).expect_err("a file");
        assert_eq!(refused.code, "clips_dir_not_writable");
        assert_eq!(root(), before);
        let other = app.dir.join("other");
        app.core.move_clips_dir(&other).expect("writable");
        assert_eq!(root(), other);
    }
}

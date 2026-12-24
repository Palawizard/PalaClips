use std::sync::Arc;

use palaclips_engine::engine::try_video_output;
use palaclips_engine::events::Localized;
use palaclips_engine::{EngineConfig, EngineError};

use super::AppCore;
use crate::hotkeys::Hotkeys;
use crate::i18n::{Language, LanguageSetting};
use crate::internal_error;
use crate::library::QUOTA_TURNED_OFF;
use crate::settings::{self, Feedback, Player, Settings, Theme};
use crate::shell::AppEvent;

impl AppCore {
    pub(crate) fn read<T: Default>(&self, pick: impl FnOnce(&Settings) -> T) -> T {
        self.settings
            .lock()
            .map(|settings| pick(&settings))
            .unwrap_or_default()
    }

    pub fn config(&self) -> EngineConfig {
        self.read(|settings| settings.engine.clone())
    }

    pub fn feedback(&self) -> Feedback {
        self.read(|settings| settings.feedback)
    }

    pub fn player(&self) -> Player {
        self.read(|settings| settings.player)
    }

    // The older interface only knows this choice: the others stay as the native app left them.
    pub fn set_full_mix_muted(&self, muted: bool) -> Result<(), Localized> {
        self.update(|settings| settings.player.mute_full_mix = muted)
    }

    pub fn theme(&self) -> Theme {
        self.read(|settings| settings.theme)
    }

    pub fn language_setting(&self) -> LanguageSetting {
        self.read(|settings| settings.language)
    }

    pub fn language(&self) -> Language {
        self.language_setting().resolve()
    }

    pub fn hotkeys(&self) -> Hotkeys {
        self.read(|settings| settings.hotkeys.clone())
    }

    pub fn performance_open(&self) -> bool {
        self.read(|settings| settings.performance_open)
    }

    pub fn onboarding_needed(&self) -> bool {
        self.read(|settings| !settings.onboarded)
    }

    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<(), Localized> {
        if !self.settings_writable {
            return Err(Localized::new("settings_read_only"));
        }
        let mut current = self.settings.lock().map_err(|_| internal_error())?;
        let mut changed = current.clone();
        change(&mut changed);
        changed.name_the_tracks();
        if let Some(path) = &self.settings_path {
            settings::save(path, &changed).map_err(|error| {
                Localized::new("settings_not_saved").with("detail", error.to_string())
            })?;
        }
        let engine_changed = current.engine != changed.engine;
        let hotkeys_changed = current.hotkeys != changed.hotkeys;
        let auto_arm_changed = current.auto_arm.enabled != changed.auto_arm.enabled;
        *current = changed;
        let engine = current.engine.clone();
        drop(current);
        if engine_changed {
            self.shell.emit(&AppEvent::ConfigChanged(Box::new(engine)));
        }
        if hotkeys_changed {
            self.shell.emit(&AppEvent::HotkeysChanged);
        }
        if auto_arm_changed {
            self.follow_games();
        }
        self.refresh_tray();
        Ok(())
    }

    pub fn set_config(
        self: &Arc<Self>,
        patch: serde_json::Value,
    ) -> Result<EngineConfig, Localized> {
        let current = self.config();
        let config = settings::patched(&current, patch)
            .map_err(|error| EngineError::InvalidConfig(error.to_string()))?;
        if current.video != config.video || current.capture != config.capture {
            try_video_output(&config, &self.encoders()?)?;
        }
        if config.records_separately() && current.record_video() != config.record_video() {
            try_video_output(&config.for_recording(), &self.encoders()?)?;
        }
        self.apply(config)?;
        Ok(self.config())
    }

    fn apply(self: &Arc<Self>, config: EngineConfig) -> Result<(), Localized> {
        config.validate()?;
        let previous = self.config().storage;
        let storage = config.storage.clone();
        let resized = previous.quota_gb != storage.quota_gb;
        let agreed = resized
            .then(|| self.agreed_by_preview(storage.quota_gb))
            .transpose()?;
        self.reconfigure(|settings| {
            if let Some(agreed) = agreed {
                let (folder, counted_ms) = agreed.unzip();
                settings.quota_folder = folder;
                settings.quota_agreed_ms = counted_ms.unwrap_or_default();
            }
            settings.engine = config;
        })?;
        if previous.clips_dir != storage.clips_dir {
            self.clear_alert(QUOTA_TURNED_OFF);
            self.reload_library_in_background();
        } else if resized {
            self.clear_alert(QUOTA_TURNED_OFF);
            self.library_changed(&[]);
        }
        Ok(())
    }

    // A change the engine refuses must not stay on the disk: it would come back at the next start.
    fn reconfigure(&self, change: impl FnOnce(&mut Settings)) -> Result<(), Localized> {
        let engine = self.engine()?;
        let before = self.read(Settings::clone);
        self.update(change)?;
        engine.configure(self.config()).map_err(|refused| {
            let undone = self.update(|settings| {
                settings.engine = before.engine;
                settings.quota_folder = before.quota_folder;
                settings.quota_agreed_ms = before.quota_agreed_ms;
                settings.language = before.language;
            });
            if let Err(error) = undone {
                tracing::warn!(
                    ?error,
                    "réglage refusé par le moteur, mais resté enregistré"
                );
            }
            refused.localized()
        })
    }

    pub fn set_language(&self, language: LanguageSetting) -> Result<Language, Localized> {
        let resolved = language.resolve();
        self.reconfigure(|settings| settings.language = language)?;
        Ok(resolved)
    }

    pub fn reset(self: &Arc<Self>) -> Result<(), Localized> {
        let defaults = Settings::default();
        // A shortcut another app holds must not keep all the rest as it was.
        let steps = [
            self.set_hotkeys(&defaults.hotkeys),
            self.set_language(defaults.language).map(|_| ()),
            self.apply(defaults.engine.clone()),
            self.update(|settings| {
                *settings = Settings {
                    onboarded: settings.onboarded,
                    told_it_stays: settings.told_it_stays,
                    hotkeys: settings.hotkeys.clone(),
                    language: settings.language,
                    engine: settings.engine.clone(),
                    ..defaults
                }
            }),
            self.set_autostart(false),
        ];
        let mut failures = steps.into_iter().filter_map(Result::err);
        let first = failures.next();
        failures.for_each(|error| self.keep_failure(error));
        first.map_or(Ok(()), Err)
    }

    pub fn autostart(&self) -> Result<bool, Localized> {
        if self.isolated {
            return Ok(false);
        }
        self.shell
            .autostart()
            .map_err(|error| Localized::new("autostart_unreadable").with("detail", error))
    }

    pub fn set_autostart(&self, enabled: bool) -> Result<(), Localized> {
        if self.isolated {
            return Ok(());
        }
        self.shell
            .set_autostart(enabled)
            .map_err(|error| Localized::new("autostart_not_changed").with("detail", error))
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    use palaclips_engine::encode::EncoderInfo;

    use super::*;
    use crate::actions::Action;
    use crate::app::AppPaths;
    use crate::settings::AtCutEnd;
    use crate::shell::Shell;
    use crate::testing::{FakeShell, Scratch, TestApp, wait_until, write_clip};

    #[test]
    fn muting_the_full_mix_keeps_the_other_choices_of_the_player() {
        let app = TestApp::new("preferences-player");
        let chosen = Player {
            mute_full_mix: true,
            play_on_click: true,
            at_cut_end: AtCutEnd::Repeat,
            tracks_height: Some(310),
        };
        app.core
            .update(|settings| settings.player = chosen)
            .expect("player");
        app.core.set_full_mix_muted(false).expect("muted");
        let kept = Player {
            mute_full_mix: false,
            ..chosen
        };
        assert_eq!(app.core.player(), kept);
        let saved = settings::load(&app.dir.join("settings.json")).settings;
        assert_eq!(saved.player, kept);
    }

    #[test]
    fn a_change_is_saved_and_only_announced_when_the_engine_settings_moved() {
        let app = TestApp::new("preferences");
        app.core
            .update(|settings| settings.theme = Theme::Light)
            .expect("theme");
        assert!(app.shell.events().is_empty());
        app.core
            .update(|settings| settings.engine.storage.quota_gb = Some(50))
            .expect("quota");
        assert!(
            matches!(&app.shell.events()[..], [AppEvent::ConfigChanged(config)] if config.storage.quota_gb == Some(50))
        );
        let saved = settings::load(&app.dir.join("settings.json")).settings;
        assert_eq!(saved.theme, Theme::Light);
        assert_eq!(saved.engine.storage.quota_gb, Some(50));
    }

    #[test]
    fn every_reader_sees_the_config_changed_elsewhere() {
        let app = TestApp::new("config-readers");
        let opened = app.core.config();
        app.core
            .update(|settings| settings.engine.replay.duration_secs += 60)
            .expect("duration");
        let read = app.core.config();
        assert_eq!(read.replay.duration_secs, opened.replay.duration_secs + 60);
        assert!(
            matches!(&app.shell.events()[..], [AppEvent::ConfigChanged(config)] if **config == read)
        );
    }

    #[test]
    fn an_invalid_change_is_refused_and_changes_nothing() {
        let app = TestApp::new("invalid-patch");
        let path = app.dir.join("settings.json");
        let saved = std::fs::read_to_string(&path).expect("saved");
        let before = app.core.config();
        for patch in [
            serde_json::json!({ "storage": { "clips_dir": "relative" } }),
            serde_json::json!({ "replay": { "duration_secs": "long" } }),
        ] {
            let refused = app.core.set_config(patch).expect_err("refused");
            assert_ne!(refused.code, "engine_stopped");
            assert_eq!(app.core.config(), before);
            assert_eq!(std::fs::read_to_string(&path).expect("saved"), saved);
        }
        assert!(app.shell.events().is_empty());
    }

    #[test]
    fn the_encoders_are_tried_for_the_first_reader_then_kept() {
        let app = TestApp::new("first-encoders");
        // Another program may hold an encoder of the machine one time and not the other.
        let names = |encoders: &[EncoderInfo]| -> Vec<String> {
            encoders
                .iter()
                .map(|encoder| encoder.name.clone())
                .collect()
        };
        let known = app.core.encoders_cache().take().expect("encoders");
        let read = app.core.encoders().expect("encoders");
        assert!(!read.is_empty());
        assert_eq!(names(&read), names(&known));
        assert_eq!(app.core.encoders_cache().as_ref(), Some(&read));
    }

    #[test]
    fn a_video_setting_no_encoder_can_hold_is_refused() {
        let app = TestApp::new("impossible-video");
        *app.core.encoders_cache() = Some(Vec::new());
        let before = app.core.config();
        let video = serde_json::to_value(&before.video).expect("video");
        let mut recording = video.clone();
        recording["fps"] = 30.into();
        for patch in [
            serde_json::json!({ "video": { "fps": 30 } }),
            serde_json::json!({ "record": { "video": recording } }),
        ] {
            let refused = app.core.set_config(patch).expect_err("refused");
            assert_ne!(refused.code, "engine_stopped");
            assert_eq!(app.core.config(), before);
        }
    }

    #[test]
    fn settings_of_a_newer_version_are_never_written_over() {
        let dir = Scratch::new("newer-settings");
        let path = dir.join("settings.json");
        let newer = r#"{ "schema_version": 99, "engine": {} }"#;
        std::fs::write(&path, newer).expect("write");
        let shell = FakeShell::default();
        let (core, problem) =
            AppCore::load(Box::new(shell.clone()), AppPaths::Inside(dir.to_path_buf()));
        assert!(problem.is_some());
        let refused = core
            .update(|settings| settings.engine.replay.duration_secs += 60)
            .expect_err("read only");
        assert_eq!(refused.code, "settings_read_only");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), newer);
        assert!(shell.events().is_empty());
    }

    #[test]
    fn unreadable_settings_and_an_old_windows_are_announced_at_the_start() {
        let dir = Scratch::new("unreadable-settings");
        std::fs::write(dir.join("settings.json"), "{ broken").expect("write");
        let (core, problem) = AppCore::load(
            Box::new(FakeShell::default()),
            AppPaths::Inside(dir.to_path_buf()),
        );
        core.warn_at_start(problem, Some(19_045));
        let alerts = core.status().expect("status").alerts;
        let codes: Vec<_> = alerts.iter().map(|alert| alert.text.code).collect();
        assert_eq!(
            codes,
            ["settings_unreadable_kept", "unsupported_windows_build"]
        );
    }

    #[test]
    fn a_change_that_cannot_be_saved_changes_nothing() {
        let app = TestApp::new("settings-not-saved");
        let before = app.core.config();
        let blocked = app.dir.join("settings.json.tmp");
        std::fs::create_dir(&blocked).expect("block the writing");
        let refused = app
            .core
            .update(|settings| settings.engine.replay.duration_secs += 60)
            .expect_err("not saved");
        assert_eq!(refused.code, "settings_not_saved");
        assert_eq!(app.core.config(), before);
        assert!(app.shell.events().is_empty());
    }

    #[test]
    fn a_change_arriving_before_the_engine_starts_wins() {
        let app = TestApp::new("early-change");
        app.core
            .update(|settings| {
                settings.engine.replay.arm_on_startup = false;
                settings.engine.replay.duration_secs = 120;
                settings.engine.audio.microphone_label = Some("Voix".into());
            })
            .expect("settings");
        app.core.start_engine().expect("engine");
        assert_eq!(app.core.config().replay.duration_secs, 120);
        let tracks = app.core.status().expect("status").tracks;
        assert!(
            tracks.iter().any(|track| track.title == "Voix"),
            "{tracks:?}"
        );
    }

    #[test]
    fn a_recording_cut_by_a_crash_is_handled_at_the_next_start() {
        const DEAD_PID: u32 = u32::MAX - 1;
        let app = TestApp::new("interrupted");
        let cut = app.dir.join("cut.mp4");
        std::fs::write(&cut, b"").expect("write");
        let journal = app.dir.join("recordings.json");
        std::fs::write(&journal, format!("{DEAD_PID}\t{}\n", cut.display())).expect("journal");
        app.core
            .update(|settings| settings.engine.replay.arm_on_startup = false)
            .expect("settings");
        app.core.start_engine().expect("engine");
        wait_until(|| !cut.exists() && !journal.exists());
    }

    fn library_event(event: &AppEvent) -> bool {
        matches!(event, AppEvent::LibraryChanged(_))
    }

    #[test]
    fn a_new_clips_folder_or_quota_refreshes_the_library() {
        let app = TestApp::with_engine("storage-change");
        app.core
            .set_config(serde_json::json!({ "storage": { "quota_gb": 5 } }))
            .expect("quota");
        assert!(app.shell.events().iter().any(library_event));

        app.shell.clear();
        let moved = app.dir.join("moved");
        write_clip(&moved.join("Jeu").join("Jeu_a.mp4"));
        app.core
            .set_config(serde_json::json!({ "storage": { "clips_dir": moved } }))
            .expect("folder");
        app.shell.wait_for(library_event);
        assert_eq!(app.core.clip_games().expect("games"), ["Jeu"]);
    }

    fn move_to(app: &TestApp, folder: &Path) {
        app.core
            .set_config(serde_json::json!({ "storage": { "clips_dir": folder } }))
            .expect("folder");
    }

    fn small_folder(app: &TestApp, name: &str) -> PathBuf {
        let folder = app.dir.join(name);
        write_clip(&folder.join(name).join("clip.mp4"));
        folder
    }

    fn set_quota(app: &TestApp, quota_gb: u32) {
        app.core
            .set_config(serde_json::json!({ "storage": { "quota_gb": quota_gb } }))
            .expect("quota");
    }

    fn quota_of(app: &TestApp) -> Option<u32> {
        app.core.config().storage.quota_gb
    }

    fn alerts(app: &TestApp) -> Vec<&'static str> {
        told(&app.core)
    }

    #[test]
    fn a_folder_already_over_the_quota_loses_nothing_and_turns_the_quota_off() {
        let app = TestApp::with_engine("quota-folder-over");
        let videos = app.large_clip("already-there", 2_000_000_000);
        move_to(&app, &small_folder(&app, "small"));
        wait_until(|| app.core.clip_games().is_ok_and(|games| games == ["small"]));
        set_quota(&app, 1);
        assert_eq!(quota_of(&app), Some(1));
        move_to(&app, &app.clips_dir());
        wait_until(|| alerts(&app) == ["quota_turned_off"]);
        assert!(videos.exists());
        assert_eq!(quota_of(&app), None);
        app.core.library_changed(&[]);
        assert!(videos.exists());
        move_to(&app, &small_folder(&app, "other"));
        wait_until(|| alerts(&app).is_empty());
    }

    #[test]
    fn the_quota_follows_to_a_folder_where_it_deletes_nothing() {
        let app = TestApp::with_engine("quota-folder-under");
        set_quota(&app, 5);
        let small = small_folder(&app, "small");
        move_to(&app, &small);
        let agreed = || app.core.read(|settings| settings.quota_folder.clone());
        wait_until(|| agreed().as_ref() == Some(&small));
        assert_eq!(quota_of(&app), Some(5));
        assert!(alerts(&app).is_empty());
    }

    #[test]
    fn a_folder_lost_when_the_quota_is_set_loses_nothing_once_it_is_back() {
        let app = TestApp::with_engine("quota-folder-lost");
        let videos = app.large_clip("already-there", 2_000_000_000);
        move_to(&app, &small_folder(&app, "small"));
        wait_until(|| app.core.clip_games().is_ok_and(|games| games == ["small"]));
        set_quota(&app, 1);
        app.lose_clips_dir();
        std::fs::write(app.clips_dir(), "not a folder").expect("write");
        move_to(&app, &app.clips_dir());
        wait_until(|| alerts(&app).contains(&"clips_folder_unreachable"));
        for quota_gb in [1, 2, 1] {
            set_quota(&app, quota_gb);
            app.core.library_changed(&[]);
        }
        std::fs::remove_file(app.clips_dir()).expect("remove");
        app.find_clips_dir();
        app.core.check_clips_folder();
        assert_eq!(alerts(&app), ["quota_turned_off"]);
        assert!(videos.exists());
    }

    #[test]
    fn another_setting_does_not_take_back_what_was_agreed_to() {
        let app = TestApp::with_engine("quota-other-setting");
        let videos = app.large_clip("already-there", 2_000_000_000);
        app.open_library();
        app.core.quota_preview(1).expect("preview");
        let other = serde_json::json!({ "replay": { "duration_secs": 45 } });
        app.core.set_config(other).expect("setting");
        set_quota(&app, 1);
        assert_eq!(alerts(&app), ["quota_deleted"]);
        assert!(!videos.exists());
    }

    #[test]
    fn a_quota_waits_for_a_clip_out_of_reach_and_then_shows_it() {
        let app = TestApp::with_engine("quota-locked");
        let videos = app.large_clip("locked", 2_000_000_000);
        let mut alone = std::fs::OpenOptions::new();
        let lock = alone.read(true).share_mode(0).open(&videos).expect("lock");
        app.open_library();
        let refused = app.core.quota_preview(1).expect_err("locked");
        let name = videos.file_name().expect("name").to_string_lossy();
        assert_eq!(refused, Localized::new("clip_busy").with("name", name));

        drop(lock);
        let preview = app.core.quota_preview(1).expect("preview");
        assert_eq!(preview.deleted.len(), 1);
        set_quota(&app, 1);
        assert_eq!(alerts(&app), ["quota_deleted"]);
        assert!(!videos.exists());
    }

    #[test]
    fn a_clip_copied_during_the_question_refuses_the_quota_and_says_why() {
        let app = TestApp::with_engine("quota-copied-meanwhile");
        let videos = app.large_clip("shown", 2_000_000_000);
        app.open_library();
        app.core.quota_preview(1).expect("preview");
        let copied = app.clip("copied");
        let mut alone = std::fs::OpenOptions::new();
        let lock = alone.read(true).share_mode(0).open(&copied).expect("lock");
        let quota = serde_json::json!({ "storage": { "quota_gb": 1 } });
        let refused = app.core.set_config(quota).expect_err("being copied");
        assert_eq!(refused.code, "clip_busy");
        assert_eq!(quota_of(&app), None);
        assert_eq!(alerts(&app), Vec::<&str>::new());
        drop(lock);
        assert!(videos.exists());
    }

    // The settings and the index are those that 1.5 leaves: neither says what the quota was agreed to for.
    fn updated_from_1_5(app: &TestApp) -> Arc<AppCore> {
        let old = serde_json::json!({
            "schema_version": 3,
            "engine": { "storage": { "clips_dir": app.clips_dir(), "quota_gb": 1 } },
        });
        std::fs::write(app.dir.join("settings.json"), old.to_string()).expect("write");
        let paths = AppPaths::Inside(app.dir.to_path_buf());
        AppCore::load(Box::new(app.shell.clone()), paths).0
    }

    fn told(core: &AppCore) -> Vec<&'static str> {
        let status = core.status().expect("status");
        status.alerts.iter().map(|alert| alert.text.code).collect()
    }

    #[test]
    fn a_quota_from_1_5_deletes_no_clip_that_was_away_during_the_update() {
        let app = TestApp::new("quota-1-5-away");
        let videos = app.large_clip("away", 2_000_000_000);
        app.open_library();
        app.lose_clips_dir();
        let core = updated_from_1_5(&app);
        core.reload_library();
        assert_eq!(told(&core), ["clips_folder_unreachable"]);
        app.find_clips_dir();
        core.check_clips_folder();
        assert!(videos.exists());
        assert_eq!(told(&core), ["quota_turned_off"]);
        assert_eq!(core.config().storage.quota_gb, None);
        core.shutdown();
    }

    #[test]
    fn a_quota_from_1_5_that_is_met_goes_on_with_the_next_clips() {
        let app = TestApp::new("quota-1-5-met");
        app.clip("old");
        app.open_library();
        app.stop_watching();
        let core = updated_from_1_5(&app);
        core.reload_library();
        assert_eq!(told(&core), Vec::<&str>::new());
        let videos = app.large_clip("new", 2_000_000_000);
        core.library_changed(std::slice::from_ref(&videos));
        assert_eq!(told(&core), ["quota_deleted"]);
        assert!(!videos.exists());
        assert_eq!(core.config().storage.quota_gb, Some(1));
        core.shutdown();
    }

    #[test]
    fn a_quota_agreed_to_in_a_folder_deletes_nothing_in_another() {
        let app = TestApp::with_engine("quota-other-folder");
        let videos = app.large_clip("already-there", 2_000_000_000);
        move_to(&app, &small_folder(&app, "small"));
        wait_until(|| app.core.clip_games().is_ok_and(|games| games == ["small"]));
        app.core.quota_preview(1).expect("preview");
        move_to(&app, &app.clips_dir());
        wait_until(|| app.core.clip_games().is_ok_and(|games| games == ["Jeu"]));
        set_quota(&app, 1);
        assert_eq!(alerts(&app), ["quota_turned_off"]);
        assert!(videos.exists());
        assert_eq!(quota_of(&app), None);
        app.core.quota_preview(1).expect("preview");
        set_quota(&app, 1);
        assert_eq!(alerts(&app), ["quota_deleted"]);
        assert!(!videos.exists());
    }

    #[test]
    fn the_tracks_are_named_in_the_language_of_the_settings_before_any_change() {
        let app = TestApp::with_engine("language-at-start");
        let names = |core: &AppCore| core.config().audio.default_names;
        let english = settings::default_names(Language::En);
        app.core.set_language(LanguageSetting::En).expect("english");
        let paths = AppPaths::Inside(app.dir.to_path_buf());
        let (started, _) = AppCore::load(Box::new(app.shell.clone()), paths);
        assert_eq!(names(&started), english);
        app.core
            .set_config(serde_json::json!({ "audio": { "record_microphone": false } }))
            .expect("change");
        assert_eq!(names(&app.core), english);
        app.core.reset().expect("reset");
        assert_eq!(
            names(&app.core),
            settings::default_names(app.core.language())
        );
    }

    #[test]
    fn a_new_language_reaches_the_track_names_and_the_tray_menu() {
        let app = TestApp::with_engine("language");
        let resolved = app
            .core
            .set_language(LanguageSetting::En)
            .expect("language");
        assert_eq!(resolved, Language::En);
        assert_eq!(
            app.core.config().audio.default_names,
            settings::default_names(Language::En)
        );
        let tray = app.shell.trays().pop().expect("tray");
        assert!(tray.tooltip.contains("Replay disarmed"), "{tray:?}");
    }

    #[test]
    fn a_default_shortcut_held_by_another_app_does_not_stop_the_reset() {
        let app = TestApp::with_engine("reset-shortcut-taken");
        let kept = Hotkeys {
            save_replay: Some("Ctrl+Shift+S".to_owned()),
            toggle_replay: None,
            toggle_recording: None,
        };
        app.core.set_hotkeys(&kept).expect("hotkeys");
        app.core
            .update(|settings| {
                settings.theme = Theme::Light;
                settings.engine.replay.duration_secs = 45;
            })
            .expect("settings");
        app.core.set_autostart(true).expect("autostart");
        app.shell.take_shortcut("Alt+F10");
        assert!(app.core.reset().is_err(), "the shortcut is told");
        let defaults = Settings::default();
        assert_eq!(app.core.hotkeys(), kept);
        assert_eq!(app.shell.registered(), ["Ctrl+Shift+S"]);
        assert_eq!(app.core.theme(), defaults.theme);
        assert_eq!(app.core.config().replay, defaults.engine.replay);
        assert_eq!(app.core.autostart(), Ok(false));
    }

    #[test]
    fn every_failure_of_a_reset_is_told() {
        let app = TestApp::with_engine("reset-failures");
        let kept = Hotkeys {
            save_replay: Some("Ctrl+Shift+S".to_owned()),
            ..Hotkeys::default()
        };
        app.core.set_hotkeys(&kept).expect("hotkeys");
        app.shell.take_shortcut("Alt+F10");
        app.shell.break_autostart();
        assert!(app.core.reset().is_err());
        assert_eq!(alerts(&app), ["autostart_not_changed"]);
    }

    #[test]
    fn a_reset_restores_the_defaults_but_not_the_first_launch() {
        let app = TestApp::with_engine("reset");
        let hotkeys = Hotkeys {
            save_replay: Some("Ctrl+Shift+S".to_owned()),
            toggle_replay: None,
            toggle_recording: None,
        };
        app.core.set_hotkeys(&hotkeys).expect("hotkeys");
        app.core
            .update(|settings| {
                settings.onboarded = true;
                settings.theme = Theme::Light;
                settings.language = LanguageSetting::En;
            })
            .expect("settings");
        app.core.set_autostart(true).expect("autostart");
        app.shell.clear();
        app.core.reset().expect("reset");
        app.shell.wait_for(library_event);
        assert_eq!(app.core.hotkeys(), Hotkeys::default());
        assert_eq!(
            app.shell.registered(),
            ["Alt+F10", "Ctrl+Alt+F10", "Ctrl+Alt+F9"]
        );
        assert!(!app.core.onboarding_needed());
        let (theme, language) = app
            .core
            .read(|settings| (settings.theme, settings.language));
        assert_eq!(theme, Settings::default().theme);
        assert_eq!(language, Settings::default().language);
        assert_eq!(app.core.config().storage.clips_dir, None);
        assert_eq!(app.core.autostart(), Ok(false));
    }

    #[test]
    fn starting_with_windows_is_read_and_written_through_the_shell() {
        let app = TestApp::new("autostart");
        assert_eq!(app.core.autostart(), Ok(false));
        app.core.set_autostart(true).expect("enable");
        assert_eq!(app.core.autostart(), Ok(true));
        app.shell.break_autostart();
        let unread = app.core.autostart().expect_err("unreadable");
        assert_eq!(unread.code, "autostart_unreadable");
        let unchanged = app.core.set_autostart(false).expect_err("unchanged");
        assert_eq!(unchanged.code, "autostart_not_changed");
    }

    #[test]
    fn isolated_data_never_touches_the_start_with_windows() {
        let dir = Scratch::new("autostart-isolated");
        let shell = FakeShell::default();
        let (core, _) = AppCore::load(Box::new(shell.clone()), AppPaths::Inside(dir.to_path_buf()));
        core.set_autostart(true).expect("enable");
        let mut core = Arc::into_inner(core).expect("only owner");
        core.isolated = true;
        assert_eq!(core.autostart(), Ok(false));
        core.set_autostart(false).expect("ignored");
        assert_eq!(shell.autostart(), Ok(true));
    }

    #[test]
    fn finishing_the_first_launch_is_remembered() {
        let app = TestApp::new("onboarding");
        assert!(app.core.onboarding_needed());
        app.core.finish_onboarding().expect("finish");
        assert!(!app.core.onboarding_needed());
        assert!(
            settings::load(&app.dir.join("settings.json"))
                .settings
                .onboarded
        );
    }

    #[test]
    fn a_change_the_engine_refuses_is_undone_in_memory_and_on_disk() {
        let app = TestApp::with_engine("refused-by-the-engine");
        let path = app.dir.join("settings.json");
        let agreed = |settings: &mut Settings| settings.quota_folder = Some(app.clips_dir());
        app.core.update(agreed).expect("quota agreed to");
        let saved = std::fs::read_to_string(&path).expect("saved");
        let (config, language) = (app.core.config(), app.core.language_setting());
        app.core.shutdown();
        let refused = app
            .core
            .set_config(serde_json::json!({ "storage": { "quota_gb": 3 } }))
            .expect_err("refused");
        assert_eq!(refused, EngineError::Stopped.localized());
        app.core
            .set_language(LanguageSetting::En)
            .expect_err("refused");
        assert_eq!(app.core.config(), config);
        assert_eq!(app.core.language_setting(), language);
        assert_eq!(std::fs::read_to_string(&path).expect("saved"), saved);
        let events = app.shell.events();
        let last = events.iter().rev().find_map(|event| match event {
            AppEvent::ConfigChanged(config) => Some(&**config),
            _ => None,
        });
        assert_eq!(last, Some(&config));
    }

    #[test]
    fn a_stopped_engine_is_reported_instead_of_ignored() {
        let app = TestApp::new("stopped-engine");
        assert!(matches!(app.core.engine(), Err(EngineError::Stopped)));
        assert!(app.core.run(Action::StartRecording).is_err());
    }
}

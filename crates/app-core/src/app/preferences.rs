use std::sync::Arc;

use palaclips_engine::config::{EncoderChoice, VideoSettings};
use palaclips_engine::encode::AdapterInfo;
use palaclips_engine::engine::{estimate_replay, try_video_output};
use palaclips_engine::events::Localized;
use palaclips_engine::{EngineConfig, EngineError};

use super::AppCore;
use crate::hotkeys::Hotkeys;
use crate::i18n::{Language, LanguageSetting};
use crate::internal_error;
use crate::library::QUOTA_TURNED_OFF;
use crate::settings::{self, DiscordPlan, Feedback, Player, Settings, Theme};
use crate::shell::AppEvent;
use crate::status::alert;
use crate::view::settings::quality::encoders::Encoders;
use crate::view::settings::quality::source_height;

fn videos_to_try(current: &EngineConfig, config: &EngineConfig) -> Vec<VideoSettings> {
    let mut changed = Vec::new();
    if current.video != config.video || current.capture != config.capture {
        changed.push(config.video.clone());
    }
    if config.records_separately() && current.record_video() != config.record_video() {
        changed.push(config.record_video());
    }
    changed
}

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

    pub fn discord_plan(&self) -> DiscordPlan {
        self.read(|settings| settings.discord)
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
        self.try_the_video(&current, &config)?;
        self.apply(config)?;
        Ok(self.config())
    }

    fn try_the_video(
        &self,
        current: &EngineConfig,
        config: &EngineConfig,
    ) -> Result<(), Localized> {
        let changed = videos_to_try(current, config);
        if changed.is_empty() {
            return Ok(());
        }
        let output = self.card_tried_first(config);
        try_video_output(config, &self.encoders()?, output.as_ref(), &changed)?;
        Ok(())
    }

    fn card_tried_first(&self, config: &EngineConfig) -> Option<AdapterInfo> {
        let automatic = config.video.encoder == EncoderChoice::Auto;
        automatic
            .then(|| self.output_adapter(&config.capture))
            .flatten()
    }

    fn apply(self: &Arc<Self>, config: EngineConfig) -> Result<(), Localized> {
        config.validate()?;
        let previous = self.config().storage;
        let storage = config.storage.clone();
        let resized = previous.quota_gb != storage.quota_gb;
        let agreed = resized
            .then(|| self.agreed_by_preview(storage.quota_gb))
            .transpose()?;
        let moved = previous.clips_dir != storage.clips_dir;
        // Cleared once the settings are saved, it could take away what the library has just said of them.
        let told = (moved || resized)
            .then(|| self.take_alert(QUOTA_TURNED_OFF))
            .flatten();
        let changed = self.reconfigure(|settings| {
            if let Some(agreed) = agreed {
                let (folder, counted_ms) = agreed.unzip();
                settings.quota_folder = folder;
                settings.quota_agreed_ms = counted_ms.unwrap_or_default();
            }
            settings.engine = config;
        });
        if let Err(refused) = changed {
            if let Some(told) = told {
                self.publish(alert(told.severity, told.text));
            }
            return Err(refused);
        }
        if moved {
            self.reload_library_in_background();
        } else if resized {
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
                tracing::warn!(?error, "setting refused by the engine, but still saved");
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
        let mut defaults = Settings::default();
        let folder = self.check_default_clips_dir(&defaults.engine.storage);
        if folder.is_err() {
            defaults.engine.storage.clips_dir = self.config().storage.clips_dir;
        }
        self.lower_for_the_processor(&mut defaults.engine);
        // A shortcut another app holds must not keep all the rest as it was.
        let steps = [
            folder,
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
        self.all_done(steps)
    }

    fn lower_for_the_processor(&self, config: &mut EngineConfig) {
        let mut encoders = Encoders::default();
        encoders.answered(self.encoders());
        encoders.set_output(&config.capture, self.output_adapter(&config.capture));
        let estimate = estimate_replay(config).ok();
        encoders.lower_for_the_processor(config, source_height(estimate.as_ref()));
    }

    pub(crate) fn all_done(
        &self,
        steps: impl IntoIterator<Item = Result<(), Localized>>,
    ) -> Result<(), Localized> {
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
mod tests;

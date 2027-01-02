use std::path::{Path, PathBuf};

use palaclips_engine::EngineConfig;
use palaclips_engine::config::{AudioSettings, DefaultNames, EncoderChoice};
use palaclips_engine::events::Localized;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::{self, Language, LanguageSetting};

pub const SETTINGS_VERSION: u32 = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtCutEnd {
    #[default]
    Continue,
    Stop,
    Repeat,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnClose {
    #[default]
    Stay,
    Quit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscordPlan {
    #[default]
    Free,
    NitroBasic,
    Nitro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoArm {
    pub enabled: bool,
    pub delay_secs: u32,
}

impl Default for AutoArm {
    fn default() -> Self {
        Self {
            enabled: false,
            delay_secs: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub engine: EngineConfig,
    pub feedback: Feedback,
    pub player: Player,
    pub hotkeys: crate::hotkeys::Hotkeys,
    pub theme: Theme,
    pub language: LanguageSetting,
    pub auto_arm: AutoArm,
    pub on_close: OnClose,
    pub discord: DiscordPlan,
    pub told_it_stays: bool,
    pub performance_open: bool,
    pub onboarded: bool,
    // Where the quota may delete clips: someone saw there what it would delete.
    pub quota_folder: Option<PathBuf>,
    pub quota_agreed_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_VERSION,
            engine: EngineConfig::default(),
            feedback: Feedback::default(),
            player: Player::default(),
            hotkeys: crate::hotkeys::Hotkeys::default(),
            theme: Theme::default(),
            language: LanguageSetting::default(),
            auto_arm: AutoArm::default(),
            on_close: OnClose::default(),
            discord: DiscordPlan::default(),
            told_it_stays: false,
            performance_open: false,
            onboarded: false,
            quota_folder: None,
            quota_agreed_ms: 0,
        }
    }
}

impl Settings {
    pub(crate) fn name_the_tracks(&mut self) {
        self.engine.audio.default_names = default_names(self.language.resolve());
    }
}

pub fn default_names(language: Language) -> DefaultNames {
    DefaultNames {
        mix: i18n::text(language, "tracks.mix"),
        microphone: i18n::text(language, "tracks.microphone"),
        game: i18n::text(language, "tracks.game"),
        desktop: i18n::text(language, "clips.desktop"),
    }
}

fn forget_default_names(audio: &mut AudioSettings) {
    let defaults = [Language::Fr, Language::En].map(default_names);
    let forget = |label: &mut Option<String>, pick: fn(&DefaultNames) -> &String| {
        if label
            .as_ref()
            .is_some_and(|name| defaults.iter().any(|names| pick(names) == name))
        {
            *label = None;
        }
    };
    forget(&mut audio.full_mix_label, |names| &names.mix);
    forget(&mut audio.microphone_label, |names| &names.microphone);
    forget(&mut audio.game_label, |names| &names.game);
}

// What a clip plays when it opens: its separate tracks, its full mix, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    Separate,
    FullMix,
    Everything,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    pub mute_full_mix: bool,
    pub solo_full_mix: bool,
    pub play_on_click: bool,
    pub at_cut_end: AtCutEnd,
    pub tracks_height: Option<u32>,
    pub tracks_folded: bool,
    pub volume: u8,
    pub ask_before_replacing: bool,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            mute_full_mix: true,
            solo_full_mix: false,
            play_on_click: false,
            at_cut_end: AtCutEnd::default(),
            tracks_height: None,
            tracks_folded: false,
            volume: 100,
            ask_before_replacing: true,
        }
    }
}

impl Player {
    pub fn opening(&self) -> Opening {
        match (self.solo_full_mix, self.mute_full_mix) {
            (true, _) => Opening::FullMix,
            (false, true) => Opening::Separate,
            (false, false) => Opening::Everything,
        }
    }

    pub fn open_with(&mut self, opening: Opening) {
        self.mute_full_mix = opening != Opening::Everything;
        self.solo_full_mix = opening == Opening::FullMix;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feedback {
    pub sound: bool,
    pub toast: bool,
}

impl Default for Feedback {
    fn default() -> Self {
        Self {
            sound: true,
            toast: true,
        }
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub settings: Settings,
    pub writable: bool,
    pub problem: Option<Localized>,
}

pub fn load(path: &Path) -> Loaded {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Loaded {
                settings: Settings::default(),
                writable: true,
                problem: None,
            };
        }
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return unreadable(path, &error.to_string());
        }
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "settings not read, file left as it is");
            return untouched(&error.to_string());
        }
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => return unreadable(path, &error.to_string()),
    };
    let version = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    if version > u64::from(SETTINGS_VERSION) {
        return Loaded {
            settings: Settings {
                onboarded: true,
                ..Settings::default()
            },
            writable: false,
            problem: Some(Localized::new("settings_newer").with("version", version)),
        };
    }
    let onboarded = value.get("onboarded").is_none_or(|flag| flag != false);
    let mut settings = match serde_json::from_value::<Settings>(value) {
        Ok(settings) => settings,
        Err(error) => return unreadable(path, &error.to_string()),
    };
    if version < 2 {
        forget_default_names(&mut settings.engine.audio);
    }
    if version < 3 && settings.engine.audio.desktop_in_full_mix {
        settings.engine.audio.desktop_excludes_palaclips = false;
    }
    if let Err(error) = settings.engine.validate() {
        return unreadable(path, &error.to_string());
    }
    // Without its date, as before 2.0, an agreement does not say which clips it was given for.
    if settings.quota_agreed_ms == 0 {
        settings.quota_folder = None;
    }
    Loaded {
        settings: Settings {
            schema_version: SETTINGS_VERSION,
            onboarded,
            ..settings
        },
        writable: true,
        problem: None,
    }
}

fn unreadable(path: &Path, reason: &str) -> Loaded {
    let backup = path.with_extension("json.bak");
    if let Err(error) = std::fs::rename(path, &backup) {
        tracing::warn!(%error, reason, path = %path.display(), "unreadable settings not set aside");
        return untouched(reason);
    }
    tracing::warn!(reason, path = %path.display(), "unreadable settings, back to the default ones");
    Loaded {
        settings: Settings {
            onboarded: true,
            ..Settings::default()
        },
        writable: true,
        problem: Some(
            Localized::new("settings_unreadable_kept")
                .with("detail", reason)
                .with("backup", backup.display().to_string()),
        ),
    }
}

fn untouched(reason: &str) -> Loaded {
    Loaded {
        settings: Settings {
            onboarded: true,
            ..Settings::default()
        },
        writable: false,
        problem: Some(Localized::new("settings_unreadable").with("detail", reason)),
    }
}

pub(crate) fn merge_patch(target: &mut Value, patch: Value) {
    match (target, patch) {
        (Value::Object(target), Value::Object(patch))
            if !target.contains_key("kind") && !patch.contains_key("kind") =>
        {
            for (key, value) in patch {
                merge_patch(target.entry(key).or_insert(Value::Null), value);
            }
        }
        (target, patch) => *target = patch,
    }
}

pub fn patched(config: &EngineConfig, patch: Value) -> serde_json::Result<EngineConfig> {
    let mut value = serde_json::to_value(config)?;
    merge_patch(&mut value, patch);
    if let Some(Value::Object(names)) = value.pointer_mut("/storage/game_names") {
        names.retain(|_, name| !name.is_null());
    }
    let mut next: EngineConfig = serde_json::from_value(value)?;
    // They follow the language: the settings do not hold them.
    next.audio
        .default_names
        .clone_from(&config.audio.default_names);
    Ok(next)
}

pub fn save(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary: PathBuf = path.with_extension("json.tmp");
    // An older version can still read the settings, unless they name a graphics card.
    let mut stored = settings.clone();
    if stored.schema_version == 4
        && !matches!(stored.engine.video.encoder, EncoderChoice::Device(_))
    {
        stored.schema_version = 3;
    }
    let text = serde_json::to_string_pretty(&stored).map_err(std::io::Error::other)?;
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests;

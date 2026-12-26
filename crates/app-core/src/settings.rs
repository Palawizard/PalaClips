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
    // Version 3 only understands string encoder choices. Keep those files usable
    // there, but let older builds protect a pinned device as a newer format.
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
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use palaclips_engine::config::{AudioCodec, ReplayStorage};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("palaclips-settings-tests")
            .join(format!("{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir.join("settings.json")
    }

    #[test]
    fn only_pinning_a_device_requires_the_new_settings_format() {
        use palaclips_engine::config::{AdapterId, AdapterLocation};
        let path = scratch("encoder-version");
        let mut settings = Settings::default();
        let adapter = AdapterId {
            vendor: 0x8086,
            device: 1,
            subsystem: 0,
            location: AdapterLocation::Pci([0, 2, 0]),
        };
        for (choice, version) in [
            (EncoderChoice::Hardware, 3),
            (EncoderChoice::Device(adapter), 4),
            (EncoderChoice::Cpu, 3),
            (EncoderChoice::Auto, 3),
        ] {
            settings.engine.video.encoder = choice;
            save(&path, &settings).expect("save");
            let stored: Value =
                serde_json::from_slice(&std::fs::read(&path).expect("file")).expect("json");
            assert_eq!(stored["schema_version"], version);
            let read = load(&path);
            assert!(read.writable && read.problem.is_none());
            assert_eq!(read.settings.engine.video.encoder, choice);
            assert_eq!(read.settings.engine.record_video().encoder, choice);
        }
    }

    #[test]
    fn patch_keeps_fields_changed_elsewhere() {
        let mut current = EngineConfig::default();
        current.replay = palaclips_engine::config::ReplaySettings {
            duration_secs: 120,
            ..current.replay
        };
        let config =
            patched(&current, serde_json::json!({ "video": { "fps": 120 } })).expect("patch");
        assert_eq!(config.replay.duration_secs, 120);
        assert_eq!(config.video.fps, 120);
        assert_eq!(config.video.bitrate_kbps, current.video.bitrate_kbps);
    }

    #[test]
    fn patch_replaces_tagged_values_whole() {
        let current = EngineConfig {
            capture: palaclips_engine::config::CaptureTarget::Window {
                exe_name: "game.exe".into(),
                title_hint: Some("Game".into()),
            },
            ..EngineConfig::default()
        };
        let config = patched(
            &current,
            serde_json::json!({ "capture": { "kind": "primary_monitor" } }),
        )
        .expect("patch");
        assert_eq!(
            config.capture,
            palaclips_engine::config::CaptureTarget::PrimaryMonitor
        );
        let saved = serde_json::to_value(&config).expect("json");
        assert!(saved["capture"].get("exe_name").is_none());
    }

    #[test]
    fn restart_cases_match_the_engine() {
        let cases: Value = serde_json::from_str(include_str!("../fixtures/restart-cases.json"))
            .expect("restart cases");
        let defaults = serde_json::to_value(EngineConfig::default()).expect("json");
        assert_eq!(
            cases["base"], defaults,
            "restart-cases.json base must be EngineConfig::default(): {defaults}"
        );
        for case in cases["cases"].as_array().expect("cases") {
            let before = case
                .get("before")
                .map_or_else(EngineConfig::default, |before| {
                    patched(&EngineConfig::default(), before.clone()).expect("before")
                });
            let after = patched(&before, case["after"].clone()).expect("after");
            assert_eq!(
                palaclips_engine::engine::needs_restart(&before, &after),
                case["restarts"].as_bool().expect("restarts"),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn missing_file_gives_writable_defaults() {
        let loaded = load(&scratch("missing"));
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.writable);
        assert!(loaded.problem.is_none());
    }

    const SETTINGS_1_2: &str = r#"{
  "engine": {
    "audio": {
      "app_tracks": [{ "enabled": true, "exe_name": "vesktop.exe", "label": "Discord", "sync_offset_ms": 0 }],
      "auto_game_track": true, "desktop_in_full_mix": false, "full_mix_label": null,
      "full_mix_sync_offset_ms": -103, "game_exe": null, "game_label": null, "game_sync_offset_ms": 0,
      "max_app_tracks": 6, "microphone_device_id": null, "microphone_gain_db": 0.0,
      "microphone_in_full_mix": true, "microphone_label": null, "microphone_sync_offset_ms": -448,
      "output_device_id": null, "record_full_mix": true, "record_microphone": true
    },
    "capture": { "kind": "primary_monitor" },
    "record": { "include_replay": false, "split": { "kind": "never" } },
    "replay": { "after_secs": 10, "arm_on_startup": true, "duration_secs": 120, "storage": "ram" },
    "schema_version": 1,
    "storage": { "clips_dir": null, "game_names": { "rocketleague.exe": "Rocket League" }, "quota_gb": null },
    "video": {
      "bitrate_kbps": 20000, "capture_cursor": true, "codec": "h264", "draw_border": false,
      "encoder": "auto", "fps": 120, "gpu_priority": "capture", "keyframe_interval_secs": 1.0,
      "quality": "light", "resolution": { "height": 1080, "kind": "height" }
    }
  },
  "feedback": { "sound": true, "toast": true },
  "hotkeys": { "save_replay": "Ctrl+F10", "toggle_recording": "Ctrl+Alt+F9", "toggle_replay": "Ctrl+Alt+F10" },
  "language": "system", "onboarded": true, "schema_version": 2, "theme": "system"
}"#;

    #[test]
    fn settings_from_1_2_record_in_the_replay_quality() {
        let path = scratch("from-1-2");
        std::fs::write(&path, SETTINGS_1_2).expect("write");
        let loaded = load(&path);
        assert!(loaded.problem.is_none());
        assert!(loaded.settings.player.mute_full_mix);
        let engine = &loaded.settings.engine;
        assert_eq!(engine.record.video, None);
        assert!(!engine.records_separately());
        assert_eq!(engine.record_video(), engine.video);
        assert_eq!(engine.video.fps, 120);
        assert_eq!(engine.replay.after_secs, 10);
        assert_eq!(engine.audio.app_tracks.len(), 1);
        assert_eq!(
            loaded.settings.hotkeys.save_replay.as_deref(),
            Some("Ctrl+F10")
        );
    }

    // What 2.0 writes on its first start.
    const SETTINGS_2_0: &str = include_str!("../fixtures/settings-2.0.json");

    #[test]
    fn settings_from_2_0_change_nothing_about_games_and_the_cross() {
        let path = scratch("from-2-0");
        std::fs::write(&path, SETTINGS_2_0).expect("write");
        let loaded = load(&path);
        assert!(loaded.problem.is_none());
        let settings = loaded.settings;
        assert!(!settings.auto_arm.enabled);
        assert_eq!(settings.auto_arm.delay_secs, 60);
        assert_eq!(settings.on_close, OnClose::Stay);
        assert!(!settings.told_it_stays);
    }

    #[test]
    fn the_sound_of_2_0_stays_in_aac() {
        assert!(!SETTINGS_2_0.contains("aac"));
        let path = scratch("codec-from-2-0");
        std::fs::write(&path, SETTINGS_2_0).expect("write");
        let loaded = load(&path);
        assert!(loaded.problem.is_none());
        assert_eq!(loaded.settings.engine.audio.codec, AudioCodec::Aac);
    }

    #[test]
    fn a_buffer_on_disk_stays_where_2_0_had_it() {
        let path = scratch("buffer-from-2-0");
        let on_disk = SETTINGS_2_0.replace(r#""storage": "ram""#, r#""storage": "disk""#);
        assert_ne!(on_disk, SETTINGS_2_0);
        std::fs::write(&path, on_disk).expect("write");
        let loaded = load(&path);
        assert!(loaded.problem.is_none());
        let replay = loaded.settings.engine.replay;
        assert_eq!(replay.storage, ReplayStorage::Disk);
        assert_eq!(replay.disk_dir, None);
        let before = palaclips_engine::paths::replay_spool_dir().expect("folder");
        assert_eq!(replay.disk_folder().expect("folder"), before);
    }

    #[test]
    fn a_clip_opens_with_the_same_sound_as_in_2_0() {
        use palaclips_engine::events::TrackKind;

        use crate::view::mix::{Loudness, heard_mix, opening_mix, player_gains};
        let kinds = [
            TrackKind::Mix,
            TrackKind::Microphone,
            TrackKind::Game,
            TrackKind::Application,
        ];
        let path = scratch("sound-from-2-0");
        for (muted, gains) in [(true, [0.0, 1.0, 1.0, 1.0]), (false, [1.0; 4])] {
            let chosen = format!(r#""mute_full_mix": {muted}"#);
            let text = SETTINGS_2_0.replace(r#""mute_full_mix": true"#, &chosen);
            assert!(text.contains(&chosen));
            std::fs::write(&path, text).expect("write");
            let player = load(&path).settings.player;
            let mix = heard_mix(&kinds, &opening_mix(kinds.len(), None), player.opening());
            assert_eq!(
                player_gains(&mix, Loudness::kept(player.volume)),
                gains,
                "{muted}"
            );
        }
    }

    #[test]
    fn a_quota_is_agreed_to_in_a_folder_only_with_the_date_of_the_agreement() {
        let path = scratch("quota-agreed");
        let agreed = |more: &str| {
            let storage = r#""storage": { "clips_dir": "C:\\Clips", "quota_gb": 50 }"#;
            let text = format!(r#"{{ {more} "engine": {{ {storage} }} }}"#);
            std::fs::write(&path, text).expect("write");
            let settings = load(&path).settings;
            assert_eq!(settings.engine.storage.quota_gb, Some(50));
            settings.quota_folder
        };
        let folder = r#""quota_folder": "C:\\Clips","#;
        assert_eq!(agreed(""), None);
        assert_eq!(agreed(folder), None);
        let dated = agreed(&format!(r#"{folder} "quota_agreed_ms": 1,"#));
        assert_eq!(dated, Some(PathBuf::from(r"C:\Clips")));
    }

    #[test]
    fn a_desktop_mix_set_before_version_three_keeps_its_output_and_calibration() {
        let path = scratch("desktop-v2");
        std::fs::write(
            &path,
            SETTINGS_1_2.replace(
                r#""desktop_in_full_mix": false"#,
                r#""desktop_in_full_mix": true"#,
            ),
        )
        .expect("write");
        let audio = load(&path).settings.engine.audio;
        assert!(audio.desktop_in_full_mix);
        assert!(!audio.desktop_excludes_palaclips);
        assert_eq!(audio.full_mix_sync_offset_ms, -103);
    }

    #[test]
    fn the_desktop_mix_leaves_palaclips_sounds_out_unless_chosen_otherwise() {
        assert!(Settings::default().engine.audio.desktop_excludes_palaclips);
        let path = scratch("desktop-sum-v2");
        std::fs::write(&path, SETTINGS_1_2).expect("write");
        assert!(load(&path).settings.engine.audio.desktop_excludes_palaclips);
        let path = scratch("desktop-v3");
        std::fs::write(
            &path,
            r#"{ "schema_version": 3, "engine": { "audio": { "desktop_in_full_mix": true } } }"#,
        )
        .expect("write");
        assert!(load(&path).settings.engine.audio.desktop_excludes_palaclips);
    }

    #[test]
    fn max_app_tracks_is_ignored_and_dropped_on_save() {
        let path = scratch("max-app-tracks");
        std::fs::write(&path, SETTINGS_1_2).expect("write");
        let loaded = load(&path);
        assert!(loaded.problem.is_none());
        save(&path, &loaded.settings).expect("save");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(!text.contains("max_app_tracks"));
    }

    #[test]
    fn saved_settings_round_trip() {
        let path = scratch("round-trip");
        let mut settings = Settings::default();
        settings.engine.replay.duration_secs = 120;
        save(&path, &settings).expect("save");
        let loaded = load(&path);
        assert_eq!(loaded.settings, settings);
        assert!(loaded.problem.is_none());
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reset() {
        let path = scratch("corrupt");
        std::fs::write(&path, "{ pas du json").expect("write");
        let loaded = load(&path);
        assert_eq!(loaded.settings.engine, EngineConfig::default());
        assert!(loaded.settings.onboarded);
        assert!(loaded.writable);
        assert!(loaded.problem.is_some());
        assert!(path.with_extension("json.bak").exists());
        assert!(!path.exists());
    }

    #[test]
    fn settings_locked_by_another_program_are_never_written_over() {
        const NOTHING: u32 = 0;
        const FILE_SHARE_DELETE: u32 = 4;
        for shared in [NOTHING, FILE_SHARE_DELETE] {
            let path = scratch("locked");
            std::fs::write(&path, "{}").expect("write");
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(shared)
                .open(&path)
                .expect("lock");
            let loaded = load(&path);
            assert!(!loaded.writable);
            assert_eq!(loaded.problem.expect("problem").code, "settings_unreadable");
            drop(lock);
            assert!(path.exists());
            assert!(load(&path).problem.is_none());
            assert!(!path.with_extension("json.bak").exists());
        }
    }

    #[test]
    fn invalid_values_are_reset() {
        let path = scratch("invalid");
        let mut settings = Settings::default();
        settings.engine.replay.duration_secs = 1;
        std::fs::write(&path, serde_json::to_string(&settings).expect("json")).expect("write");
        let loaded = load(&path);
        assert_eq!(loaded.settings.engine, EngineConfig::default());
        assert!(loaded.problem.is_some());
    }

    #[test]
    fn only_a_first_launch_needs_onboarding() {
        assert!(!load(&scratch("first-launch")).settings.onboarded);
        let path = scratch("before-onboarding");
        std::fs::write(&path, r#"{ "schema_version": 2, "engine": {} }"#).expect("write");
        assert!(load(&path).settings.onboarded);
        std::fs::write(&path, r#"{ "schema_version": 2, "onboarded": false }"#).expect("write");
        assert!(!load(&path).settings.onboarded);
    }

    #[test]
    fn newer_format_is_left_untouched() {
        let path = scratch("newer");
        let text = r#"{ "schema_version": 99, "engine": {} }"#;
        std::fs::write(&path, text).expect("write");
        let loaded = load(&path);
        assert!(!loaded.writable);
        assert!(loaded.problem.is_some());
        assert_eq!(std::fs::read_to_string(&path).expect("read"), text);
    }

    #[test]
    fn default_names_follow_the_language() {
        let french = default_names(Language::Fr);
        assert_eq!(french.mix, "Mix complet");
        assert_eq!(french.desktop, "Bureau");
        let english = default_names(Language::En);
        assert_eq!(english.mix, "Full mix");
        assert_eq!(english.microphone, "Mic");
        assert_eq!(english.game, "Game");
        assert_eq!(english.desktop, "Desktop");
        let spanish = default_names(Language::Es);
        assert_eq!(spanish.mix, "Mezcla completa");
        assert_eq!(spanish.microphone, "Micro");
        assert_eq!(spanish.game, "Juego");
        assert_eq!(spanish.desktop, "Escritorio");
        let chinese = default_names(Language::ZhCn);
        assert_eq!(chinese.mix, "完整混音");
        assert_eq!(chinese.microphone, "麦克风");
        assert_eq!(chinese.game, "游戏");
        assert_eq!(chinese.desktop, "桌面");
    }

    #[test]
    fn version_one_names_equal_to_a_default_become_default_again() {
        let path = scratch("migrate-names");
        std::fs::write(
            &path,
            r#"{ "schema_version": 1, "engine": { "audio": {
                "full_mix_label": "Mix complet", "microphone_label": "Mic", "game_label": "Partie"
            } } }"#,
        )
        .expect("write");
        let audio = load(&path).settings.engine.audio;
        assert_eq!(audio.full_mix_label, None);
        assert_eq!(audio.microphone_label, None);
        assert_eq!(audio.game_label.as_deref(), Some("Partie"));
    }

    #[test]
    fn a_default_name_chosen_after_the_migration_is_kept() {
        let path = scratch("keep-names");
        std::fs::write(
            &path,
            r#"{ "schema_version": 2, "engine": { "audio": { "game_label": "Jeu" } } }"#,
        )
        .expect("write");
        assert_eq!(
            load(&path).settings.engine.audio.game_label.as_deref(),
            Some("Jeu")
        );
    }

    #[test]
    fn player_choices_missing_from_an_older_file_take_their_defaults() {
        let path = scratch("player-partial");
        let text = r#"{ "schema_version": 3, "player": { "mute_full_mix": false } }"#;
        std::fs::write(&path, text).expect("write");
        let loaded = load(&path);
        assert!(loaded.problem.is_none());
        let expected = Player {
            mute_full_mix: false,
            solo_full_mix: false,
            play_on_click: false,
            at_cut_end: AtCutEnd::Continue,
            tracks_height: None,
            tracks_folded: false,
            volume: 100,
            ask_before_replacing: true,
        };
        assert_eq!(loaded.settings.player, expected);
        assert_eq!(expected.opening(), Opening::Everything);
    }

    #[test]
    fn what_a_clip_opens_with_is_read_back_as_it_was_chosen() {
        let path = scratch("player-opening");
        assert_eq!(Player::default().opening(), Opening::Separate);
        for opening in [Opening::FullMix, Opening::Everything, Opening::Separate] {
            let mut settings = Settings::default();
            settings.player.open_with(opening);
            save(&path, &settings).expect("saved");
            assert_eq!(load(&path).settings.player.opening(), opening);
        }
    }

    #[test]
    fn player_choices_are_read_back_as_they_were_written() {
        let path = scratch("player-written");
        let text = r#"{ "schema_version": 3, "player": { "play_on_click": true, "at_cut_end": "repeat", "tracks_height": 310, "tracks_folded": true, "volume": 35 } }"#;
        std::fs::write(&path, text).expect("write");
        let player = load(&path).settings.player;
        assert!(player.mute_full_mix && player.play_on_click);
        assert_eq!(player.at_cut_end, AtCutEnd::Repeat);
        assert_eq!(player.tracks_height, Some(310));
        assert!(player.tracks_folded);
        assert_eq!(player.volume, 35);
    }

    #[test]
    fn an_unknown_choice_for_the_end_of_the_cut_is_refused_like_a_damaged_file() {
        let path = scratch("player-unknown");
        let text = r#"{ "schema_version": 3, "player": { "at_cut_end": "rewind" } }"#;
        std::fs::write(&path, text).expect("write");
        let loaded = load(&path);
        assert_eq!(loaded.settings.player, Player::default());
        assert!(loaded.problem.is_some() && loaded.writable);
        assert!(path.with_extension("json.bak").exists());
    }

    #[test]
    fn missing_fields_take_their_defaults() {
        let path = scratch("partial");
        std::fs::write(
            &path,
            r#"{ "schema_version": 1, "engine": { "replay": { "duration_secs": 30 } } }"#,
        )
        .expect("write");
        let loaded = load(&path);
        assert_eq!(loaded.settings.engine.replay.duration_secs, 30);
        assert_eq!(loaded.settings.engine.video, EngineConfig::default().video);
        assert_eq!(loaded.settings.engine.games, EngineConfig::default().games);
    }
}

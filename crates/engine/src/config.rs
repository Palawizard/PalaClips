mod audio;
mod games;
mod record;
mod replay;
mod storage;
mod video;

use serde::{Deserialize, Serialize};

pub use self::audio::{
    AUDIO_KBPS, AppTrack, AudioCodec, AudioSettings, DEFAULT_AUDIO_KBPS, DefaultNames,
    MICROPHONE_GAIN_RANGE_DB, SYNC_OFFSET_RANGE_MS,
};
pub use self::games::GameSettings;
pub use self::record::{RecordSettings, RecordSplit, RecordVideo, SPLIT_MEGABYTES, SPLIT_MINUTES};
pub(crate) use self::replay::DISK_FOLDER;
pub use self::replay::{MAX_AFTER_SECS, ReplaySettings, ReplayStorage, buffer_folder_in};
pub use self::storage::{NameProblem, QUOTA_GB, StorageSettings, check_file_name, quota_bytes};
pub use self::video::{
    AdapterId, AdapterLocation, EncoderChoice, GpuPriority, OutputResolution, VideoCodec,
    VideoQuality, VideoSettings,
};
use crate::error::Result;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineConfig {
    pub schema_version: u32,
    pub capture: CaptureTarget,
    pub video: VideoSettings,
    pub audio: AudioSettings,
    pub replay: ReplaySettings,
    pub record: RecordSettings,
    pub storage: StorageSettings,
    pub games: GameSettings,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            capture: CaptureTarget::default(),
            video: VideoSettings::default(),
            audio: AudioSettings::default(),
            replay: ReplaySettings::default(),
            record: RecordSettings::default(),
            storage: StorageSettings::default(),
            games: GameSettings::default(),
        }
    }
}

impl EngineConfig {
    pub fn validate(&self) -> Result<()> {
        self.video.validate()?;
        self.record_video().validate()?;
        self.audio.validate()?;
        self.replay.validate()?;
        self.record.validate()?;
        self.storage.validate()?;
        self.games.validate()?;
        Ok(())
    }
}

impl EngineConfig {
    pub fn record_video(&self) -> VideoSettings {
        match self.record.video {
            Some(record) => record.over(&self.video),
            None => self.video.clone(),
        }
    }

    pub fn for_recording(&self) -> Self {
        Self {
            video: self.record_video(),
            ..self.clone()
        }
    }

    pub fn records_separately(&self) -> bool {
        self.record_video() != self.video
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureTarget {
    Monitor {
        device_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        monitor_path: Option<String>,
    },
    Window {
        exe_name: String,
        title_hint: Option<String>,
    },
    #[default]
    PrimaryMonitor,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_keeps_its_stable_path_and_old_settings_still_load() {
        let saved = CaptureTarget::Monitor {
            device_name: r"\\.\DISPLAY2".into(),
            monitor_path: Some(r"\\?\DISPLAY#GBT274A#UID4357".into()),
        };
        let json = serde_json::to_string(&saved).expect("json");
        assert_eq!(
            serde_json::from_str::<CaptureTarget>(&json).expect("relu"),
            saved
        );
        let old: CaptureTarget =
            serde_json::from_str(r#"{"kind":"monitor","device_name":"\\\\.\\DISPLAY2"}"#)
                .expect("ancien format");
        assert_eq!(
            old,
            CaptureTarget::Monitor {
                device_name: r"\\.\DISPLAY2".into(),
                monitor_path: None,
            }
        );
    }

    #[test]
    fn default_config_is_valid() {
        EngineConfig::default().validate().expect("valid default");
    }

    fn with_game_name(name: &str) -> EngineConfig {
        let mut config = EngineConfig::default();
        config
            .storage
            .game_names
            .insert("game.exe".into(), name.into());
        config
    }

    #[test]
    fn game_names_must_be_valid_folder_names() {
        with_game_name("Rocket League")
            .validate()
            .expect("plain name");
        with_game_name("Tom & Jerry").validate().expect("ampersand");
        assert!(with_game_name("").validate().is_err());
        assert!(with_game_name("   ").validate().is_err());
        assert!(with_game_name("Half-Life: Alyx").validate().is_err());
        assert!(with_game_name("CS2 ").validate().is_err());
        assert!(with_game_name("a/b").validate().is_err());
        assert!(with_game_name("Rocket  League").validate().is_err());
    }

    #[test]
    fn windows_reserved_names_are_refused() {
        for name in ["CON", "nul", "Aux.txt", "COM1", "lpt9"] {
            assert!(with_game_name(name).validate().is_err(), "{name}");
        }
        for name in ["Console", "COM", "COM10", "Nullpomme", "LPT0"] {
            with_game_name(name).validate().expect(name);
        }
    }

    #[test]
    fn buffer_dir_must_be_absolute() {
        let mut config = EngineConfig::default();
        config.replay.disk_dir = Some("Buffer".into());
        assert!(config.validate().is_err());
        config.replay.disk_dir = Some("D:\\Buffer".into());
        assert!(config.validate().is_ok());
    }

    #[test]
    fn clips_dir_must_be_absolute() {
        let mut config = EngineConfig::default();
        config.storage.clips_dir = Some("Clips".into());
        assert!(config.validate().is_err());
        config.storage.clips_dir = Some("D:\\Clips".into());
        config.validate().expect("absolute path");
    }

    #[test]
    fn json_round_trip() {
        let cfg = EngineConfig::default();
        let json = serde_json::to_string(&cfg).expect("serialize");
        let back: EngineConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(cfg, back);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let back: EngineConfig = serde_json::from_str("{}").expect("deserialize");
        assert_eq!(back, EngineConfig::default());
    }

    #[test]
    fn duplicate_app_is_rejected() {
        let mut cfg = EngineConfig::default();
        for name in ["Discord.exe", "discord.exe"] {
            cfg.audio.app_tracks.push(AppTrack {
                exe_name: name.into(),
                label: "Discord".into(),
                enabled: true,
                sync_offset_ms: 0,
            });
        }
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn sync_offsets_beyond_one_second_are_rejected() {
        let mut cfg = EngineConfig::default();
        cfg.audio.full_mix_sync_offset_ms = -100;
        assert!(cfg.validate().is_ok());
        cfg.audio.microphone_sync_offset_ms = 1_001;
        assert!(cfg.validate().is_err());
        cfg.audio.microphone_sync_offset_ms = 0;
        cfg.audio.game_sync_offset_ms = -1_001;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn sound_bitrates_out_of_range_are_rejected() {
        let mut cfg = EngineConfig::default();
        for kbps in [64, 320] {
            cfg.audio.bitrate_kbps = kbps;
            cfg.validate().expect("bitrate");
        }
        for kbps in [63, 321] {
            cfg.audio.bitrate_kbps = kbps;
            assert!(cfg.validate().is_err(), "{kbps}");
        }
    }

    #[test]
    fn empty_track_names_are_rejected() {
        let mut cfg = EngineConfig::default();
        cfg.audio.microphone_label = Some("  ".into());
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn many_app_tracks_are_accepted() {
        let mut cfg = EngineConfig::default();
        cfg.audio.app_tracks = (0..32)
            .map(|index| AppTrack {
                exe_name: format!("app-{index}.exe"),
                label: format!("App {index}"),
                enabled: true,
                sync_offset_ms: 0,
            })
            .collect();
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn out_of_range_fps_is_rejected() {
        let mut cfg = EngineConfig::default();
        cfg.video.fps = 500;
        assert!(cfg.validate().is_err());
    }
}

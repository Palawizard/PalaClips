use serde::{Deserialize, Serialize};

use crate::audio::SAMPLE_RATE;
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::error::{EngineError, Result};

pub const SYNC_OFFSET_RANGE_MS: std::ops::RangeInclusive<i32> = -1_000..=1_000;
pub const MICROPHONE_GAIN_RANGE_DB: std::ops::RangeInclusive<f32> = -20.0..=20.0;
pub const AUDIO_KBPS: std::ops::RangeInclusive<u32> = 64..=320;
pub const DEFAULT_AUDIO_KBPS: u32 = 192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    #[default]
    Aac,
    Opus,
}

impl AudioCodec {
    pub const ALL: [Self; 2] = [Self::Aac, Self::Opus];

    pub fn label(self) -> &'static str {
        match self {
            Self::Aac => "AAC",
            Self::Opus => "Opus",
        }
    }

    // How long one packet lasts.
    pub(crate) fn packet(self) -> Hns {
        let samples = match self {
            Self::Aac => 1_024,
            Self::Opus => 960,
        };
        Hns(samples * HNS_PER_SECOND / i64::from(SAMPLE_RATE))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppTrack {
    pub exe_name: String,
    pub label: String,
    pub enabled: bool,
    #[serde(default)]
    pub sync_offset_ms: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultNames {
    pub mix: String,
    pub microphone: String,
    pub game: String,
    pub desktop: String,
}

impl Default for DefaultNames {
    fn default() -> Self {
        Self {
            mix: "Mix complet".into(),
            microphone: "Micro".into(),
            game: "Jeu".into(),
            desktop: crate::games::DESKTOP_GAME.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub codec: AudioCodec,
    pub bitrate_kbps: u32,
    pub record_full_mix: bool,
    pub full_mix_label: Option<String>,
    pub output_device_id: Option<String>,
    pub full_mix_sync_offset_ms: i32,
    pub desktop_in_full_mix: bool,
    pub desktop_excludes_palaclips: bool,
    pub record_microphone: bool,
    pub microphone_label: Option<String>,
    pub microphone_device_id: Option<String>,
    pub microphone_gain_db: f32,
    pub microphone_sync_offset_ms: i32,
    pub microphone_in_full_mix: bool,
    pub app_tracks: Vec<AppTrack>,
    pub auto_game_track: bool,
    pub game_label: Option<String>,
    pub game_sync_offset_ms: i32,
    pub game_exe: Option<String>,
    #[serde(skip)]
    pub default_names: DefaultNames,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            codec: AudioCodec::default(),
            bitrate_kbps: DEFAULT_AUDIO_KBPS,
            record_full_mix: true,
            full_mix_label: None,
            output_device_id: None,
            full_mix_sync_offset_ms: 0,
            desktop_in_full_mix: false,
            desktop_excludes_palaclips: true,
            record_microphone: true,
            microphone_label: None,
            microphone_device_id: None,
            microphone_gain_db: 0.0,
            microphone_sync_offset_ms: 0,
            microphone_in_full_mix: true,
            app_tracks: Vec::new(),
            auto_game_track: true,
            game_label: None,
            game_sync_offset_ms: 0,
            game_exe: None,
            default_names: DefaultNames::default(),
        }
    }
}

impl AudioSettings {
    pub fn full_mix_title(&self) -> &str {
        self.full_mix_label
            .as_deref()
            .unwrap_or(&self.default_names.mix)
    }

    pub fn microphone_title(&self) -> &str {
        self.microphone_label
            .as_deref()
            .unwrap_or(&self.default_names.microphone)
    }

    pub fn game_title(&self) -> &str {
        self.game_label
            .as_deref()
            .unwrap_or(&self.default_names.game)
    }

    pub fn desktop_name(&self) -> &str {
        &self.default_names.desktop
    }

    pub fn same_sources(&self, other: &Self) -> bool {
        self.without_names() == other.without_names()
    }

    fn without_names(&self) -> Self {
        Self {
            full_mix_label: None,
            microphone_label: None,
            game_label: None,
            default_names: DefaultNames::default(),
            app_tracks: self
                .app_tracks
                .iter()
                .map(|track| AppTrack {
                    label: String::new(),
                    ..track.clone()
                })
                .collect(),
            ..self.clone()
        }
    }

    pub(super) fn validate(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for track in &self.app_tracks {
            if !seen.insert(track.exe_name.to_ascii_lowercase()) {
                return Err(EngineError::InvalidConfig(format!(
                    "the application {} is selected twice",
                    track.exe_name
                )));
            }
        }
        if !AUDIO_KBPS.contains(&self.bitrate_kbps) {
            return Err(EngineError::InvalidConfig(
                "the audio bitrate must be between 64 and 320 kb/s".into(),
            ));
        }
        if !MICROPHONE_GAIN_RANGE_DB.contains(&self.microphone_gain_db) {
            return Err(EngineError::InvalidConfig(
                "the microphone gain must be between -20 and +20 dB".into(),
            ));
        }
        let labels = [
            self.full_mix_label.as_deref(),
            self.microphone_label.as_deref(),
            self.game_label.as_deref(),
        ]
        .into_iter()
        .flatten()
        .chain(self.app_tracks.iter().map(|track| track.label.as_str()));
        for label in labels {
            if label.trim().is_empty() {
                return Err(EngineError::InvalidConfig(
                    "the name of a track can not be empty".into(),
                ));
            }
        }
        let offsets = [
            self.full_mix_sync_offset_ms,
            self.microphone_sync_offset_ms,
            self.game_sync_offset_ms,
        ]
        .into_iter()
        .chain(self.app_tracks.iter().map(|track| track.sync_offset_ms));
        for offset in offsets {
            if !SYNC_OFFSET_RANGE_MS.contains(&offset) {
                return Err(EngineError::InvalidConfig(
                    "the sync offset of a track must be between -1000 and +1000 ms".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn total_kbps(&self, tracks: usize) -> u32 {
        self.bitrate_kbps.saturating_mul(tracks as u32)
    }

    pub fn track_count(&self) -> usize {
        usize::from(self.record_full_mix)
            + usize::from(self.record_microphone)
            + self.app_tracks.iter().filter(|t| t.enabled).count()
            + usize::from(self.auto_game_track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_without_track_names_get_the_defaults() {
        let audio: AudioSettings =
            serde_json::from_str(r#"{"record_full_mix":true,"max_app_tracks":4}"#).expect("parse");
        assert_eq!(audio.full_mix_label, None);
        assert_eq!(audio.full_mix_title(), "Mix complet");
        assert_eq!(audio.game_title(), "Jeu");
    }

    #[test]
    fn default_names_are_never_written_to_the_settings() {
        let mut audio = AudioSettings::default();
        audio.default_names.mix = "Full mix".into();
        audio.game_label = Some("Partie".into());
        let json = serde_json::to_value(&audio).expect("json");
        assert!(json.get("default_names").is_none());
        assert_eq!(json["full_mix_label"], serde_json::Value::Null);
        assert_eq!(json["game_label"], "Partie");
        assert_eq!(audio.full_mix_title(), "Full mix");
        assert_eq!(audio.desktop_name(), "Bureau");
    }

    #[test]
    fn renaming_or_translating_a_track_keeps_the_same_sources() {
        let audio = AudioSettings::default();
        let mut renamed = audio.clone();
        renamed.microphone_label = Some("Voix".into());
        renamed.default_names.game = "Game".into();
        renamed.default_names.desktop = "Desktop".into();
        assert!(audio.same_sources(&renamed));
        let mut muted = audio.clone();
        muted.record_microphone = false;
        assert!(!audio.same_sources(&muted));
        let mut lighter = audio.clone();
        lighter.bitrate_kbps = 128;
        assert!(!audio.same_sources(&lighter));
    }
}

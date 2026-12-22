use serde::{Deserialize, Serialize};

use super::video::{OutputResolution, VideoCodec, VideoQuality, VideoSettings};
use crate::error::{EngineError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordSplit {
    #[default]
    Never,
    Duration {
        minutes: u32,
    },
    Size {
        megabytes: u32,
    },
}

pub const SPLIT_MINUTES: std::ops::RangeInclusive<u32> = 1..=600;
pub const SPLIT_MEGABYTES: std::ops::RangeInclusive<u32> = 100..=1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordSettings {
    pub include_replay: bool,
    pub split: RecordSplit,
    pub video: Option<RecordVideo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordVideo {
    pub fps: u32,
    pub resolution: OutputResolution,
    pub codec: VideoCodec,
    pub quality: VideoQuality,
    pub bitrate_kbps: u32,
}

impl RecordVideo {
    pub fn from_video(video: &VideoSettings) -> Self {
        Self {
            fps: video.fps,
            resolution: video.resolution,
            codec: video.codec,
            quality: video.quality,
            bitrate_kbps: video.bitrate_kbps,
        }
    }

    pub fn over(self, video: &VideoSettings) -> VideoSettings {
        VideoSettings {
            fps: self.fps,
            resolution: self.resolution,
            codec: self.codec,
            quality: self.quality,
            bitrate_kbps: self.bitrate_kbps,
            ..video.clone()
        }
    }
}

impl RecordSettings {
    pub(super) fn validate(&self) -> Result<()> {
        match self.split {
            RecordSplit::Duration { minutes } if !SPLIT_MINUTES.contains(&minutes) => {
                Err(EngineError::InvalidConfig(
                    "le découpage par durée doit être entre 1 et 600 min".into(),
                ))
            }
            RecordSplit::Size { megabytes } if !SPLIT_MEGABYTES.contains(&megabytes) => {
                Err(EngineError::InvalidConfig(
                    "le découpage par taille doit être entre 100 Mo et 1 To".into(),
                ))
            }
            _ => Ok(()),
        }
    }
}

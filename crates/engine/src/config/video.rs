use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
}

impl VideoCodec {
    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Av1 => "AV1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoQuality {
    Quality,
    #[default]
    Balanced,
    Light,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuPriority {
    #[default]
    Game,
    Capture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncoderChoice {
    #[default]
    Auto,
    Hardware,
    Cpu,
    Device(AdapterId),
}

// DXGI enumeration order and LUIDs can change after a reboot. Prefer the PCI
// location, including for two boards of the same model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterId {
    pub vendor: u32,
    pub device: u32,
    pub subsystem: u32,
    pub location: AdapterLocation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum AdapterLocation {
    Pci([u32; 3]),
    Luid([u32; 2]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutputResolution {
    Native,
    Height { height: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    pub fps: u32,
    pub resolution: OutputResolution,
    pub codec: VideoCodec,
    pub encoder: EncoderChoice,
    pub quality: VideoQuality,
    pub bitrate_kbps: u32,
    pub keyframe_interval_secs: f32,
    pub capture_cursor: bool,
    pub draw_border: bool,
    pub gpu_priority: GpuPriority,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            fps: 60,
            resolution: OutputResolution::Native,
            codec: VideoCodec::H264,
            encoder: EncoderChoice::Auto,
            quality: VideoQuality::Balanced,
            bitrate_kbps: 40_000,
            keyframe_interval_secs: 1.0,
            capture_cursor: true,
            draw_border: false,
            gpu_priority: GpuPriority::Game,
        }
    }
}

impl VideoSettings {
    pub fn bitrate_kbps_for(&self, width: u32, height: u32) -> u32 {
        self.preset_kbps(self.quality, width, height)
    }

    pub fn preset_kbps(&self, quality: VideoQuality, width: u32, height: u32) -> u32 {
        let bits_per_pixel = match quality {
            VideoQuality::Quality => 0.30,
            VideoQuality::Balanced => 0.18,
            VideoQuality::Light => 0.08,
            VideoQuality::Custom => return self.bitrate_kbps,
        };
        let kbps = width as f64 * height as f64 * self.fps as f64 * bits_per_pixel / 1_000.0;
        (kbps.round() as u32).clamp(1_000, 200_000)
    }

    pub fn validate(&self) -> Result<()> {
        if !(10..=240).contains(&self.fps) {
            return Err(EngineError::InvalidConfig(
                "the frame rate must be between 10 and 240".into(),
            ));
        }
        if self.quality == VideoQuality::Custom && !(1_000..=200_000).contains(&self.bitrate_kbps) {
            return Err(EngineError::InvalidConfig(
                "the bitrate must be between 1 and 200 Mb/s".into(),
            ));
        }
        if !(0.25..=4.0).contains(&self.keyframe_interval_secs) {
            return Err(EngineError::InvalidConfig(
                "the keyframe interval must be between 0.25 and 4 s".into(),
            ));
        }
        if let OutputResolution::Height { height } = self.resolution
            && !(360..=4320).contains(&height)
        {
            return Err(EngineError::InvalidConfig(
                "the output height must be between 360 and 4320 px".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_presets_scale_bitrate_with_pixels_per_second() {
        let mut video = VideoSettings::default();
        assert_eq!(video.bitrate_kbps_for(2560, 1440), 39_813);
        video.quality = VideoQuality::Light;
        assert_eq!(video.bitrate_kbps_for(1920, 1080), 9_953);
        video.quality = VideoQuality::Quality;
        video.fps = 240;
        assert_eq!(video.bitrate_kbps_for(3840, 2160), 200_000);
        video.quality = VideoQuality::Custom;
        video.bitrate_kbps = 12_000;
        assert_eq!(video.bitrate_kbps_for(3840, 2160), 12_000);
    }
}

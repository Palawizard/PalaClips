use serde::Serialize;

use crate::capture::target_size;
use crate::clock::Hns;
use crate::config::{CaptureTarget, EngineConfig, VideoSettings};
use crate::encode::{AdapterInfo, EncoderInfo, Size, output_size, try_capture_route, try_output};
use crate::error::Result;
use crate::replay::{buffer_window, estimate_buffer_bytes, estimate_file_bytes};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ReplayEstimate {
    pub source_width: u32,
    pub source_height: u32,
    pub width: u32,
    pub height: u32,
    pub video_kbps: u32,
    pub audio_tracks: usize,
    pub bytes: u64,
    pub file_bytes_per_minute: u64,
}

pub fn estimate_replay(config: &EngineConfig) -> Result<ReplayEstimate> {
    let (width, height) = target_size(&config.capture)?;
    Ok(estimate_replay_of(config, Size::new(width, height)))
}

pub fn estimate_replay_of(config: &EngineConfig, source: Size) -> ReplayEstimate {
    let size = output_size(source, config.video.resolution);
    let video_kbps = config.video.bitrate_kbps_for(size.width, size.height);
    let audio_tracks = config.audio.track_count();
    let total_kbps = video_kbps.saturating_add(config.audio.total_kbps(audio_tracks));
    ReplayEstimate {
        source_width: source.width,
        source_height: source.height,
        width: size.width,
        height: size.height,
        video_kbps,
        audio_tracks,
        bytes: estimate_buffer_bytes(total_kbps, ring_window(config)),
        file_bytes_per_minute: estimate_file_bytes(total_kbps, 60.0),
    }
}

pub(super) fn ring_window(config: &EngineConfig) -> Hns {
    buffer_window(
        config.replay.duration_secs,
        config.video.keyframe_interval_secs,
    )
}

// The card of the screen has to make both videos. The default one is only asked for what changes.
pub fn try_video_output(
    config: &EngineConfig,
    encoders: &[EncoderInfo],
    output: Option<&AdapterInfo>,
    changed: &[VideoSettings],
) -> Result<()> {
    let (width, height) = target_size(&config.capture)?;
    let source = Size::new(width, height);
    let both = [config.video.clone(), config.record_video()];
    let saved = config.video.encoder;
    try_capture_route(saved, card_for(config, output), false, |choice| {
        let videos = if choice == saved { changed } else { &both };
        videos.iter().try_for_each(|video| {
            let size = output_size(source, video.resolution);
            try_output(encoders, video.codec, choice, size, video.fps)
        })
    })
}

// A window can move to the screen of the default card, which then has to make the video.
fn card_for<'a>(config: &EngineConfig, output: Option<&'a AdapterInfo>) -> Option<&'a AdapterInfo> {
    output.filter(|_| !matches!(config.capture, CaptureTarget::Window { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AdapterId, AdapterLocation, AppTrack, OutputResolution, VideoQuality};
    use crate::engine::audio_sources;

    const SCREEN: Size = Size {
        width: 2560,
        height: 1440,
    };

    fn config() -> EngineConfig {
        let mut config = EngineConfig::default();
        config.video.quality = VideoQuality::Custom;
        config.video.bitrate_kbps = 10_000;
        config
    }

    #[test]
    fn a_window_only_counts_on_the_default_card() {
        let card = AdapterInfo {
            id: AdapterId {
                vendor: 1,
                device: 2,
                subsystem: 3,
                location: AdapterLocation::Pci([1, 0, 0]),
            },
            name: "Screen".into(),
            is_default: false,
        };
        let mut config = config();
        assert_eq!(card_for(&config, Some(&card)), Some(&card));
        config.capture = CaptureTarget::Window {
            exe_name: "game.exe".into(),
            title_hint: None,
        };
        assert_eq!(card_for(&config, Some(&card)), None);
    }

    #[test]
    fn a_heavier_sound_makes_heavier_clips() {
        let mut config = config();
        let before = estimate_replay_of(&config, SCREEN);
        assert_eq!(before.audio_tracks, 3);
        config.audio.bitrate_kbps = 320;
        let after = estimate_replay_of(&config, SCREEN);
        let added = 3 * (320 - 192) * 1_000 / 8 * 60;
        assert_eq!(
            after.file_bytes_per_minute - before.file_bytes_per_minute,
            added + added / 100
        );
        assert!(after.bytes > before.bytes);
    }

    #[test]
    fn an_image_is_never_taller_than_its_source() {
        let mut config = config();
        for (height, wanted) in [(1080, (1920, 1080)), (2160, (2560, 1440))] {
            config.video.resolution = OutputResolution::Height { height };
            let estimate = estimate_replay_of(&config, SCREEN);
            assert_eq!((estimate.width, estimate.height), wanted);
            assert_eq!(
                (estimate.source_width, estimate.source_height),
                (2560, 1440)
            );
        }
    }

    #[test]
    fn the_tracks_counted_are_the_ones_recorded() {
        let mut config = config();
        let app = |exe: &str, enabled| AppTrack {
            exe_name: exe.into(),
            label: exe.into(),
            enabled,
            sync_offset_ms: 0,
        };
        config.audio.app_tracks = vec![app("a.exe", true), app("b.exe", false)];
        config.audio.record_microphone = false;
        assert_eq!(config.audio.track_count(), audio_sources(&config).len());
    }
}

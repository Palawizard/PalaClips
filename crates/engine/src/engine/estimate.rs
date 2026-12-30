use serde::Serialize;

use crate::capture::target_size;
use crate::clock::Hns;
use crate::config::{EncoderChoice, EngineConfig, VideoSettings};
use crate::encode::{
    AdapterInfo, EncoderInfo, Size, output_size, pick_encoder, stand_in, try_capture_route,
    try_output,
};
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

pub fn try_video_output(
    config: &EngineConfig,
    encoders: &[EncoderInfo],
    output: Option<&AdapterInfo>,
    changed: &[VideoSettings],
) -> Result<()> {
    let (width, height) = target_size(&config.capture)?;
    let source = Size::new(width, height);
    let accepts = |choice, video: &VideoSettings| {
        let size = output_size(source, video.resolution);
        try_output(encoders, video.codec, choice, size, video.fps)
    };
    try_change(config, encoders, output, changed, accepts)
}

fn try_change(
    config: &EngineConfig,
    encoders: &[EncoderInfo],
    output: Option<&AdapterInfo>,
    changed: &[VideoSettings],
    mut accepts: impl FnMut(EncoderChoice, &VideoSettings) -> Result<()>,
) -> Result<()> {
    let card = card_to_ask(config, encoders, output);
    try_videos(config, card, changed, &mut accepts)?;
    // Without the replay, the recording opens on its own and may get another card.
    let alone = config.for_recording();
    if card == output || !config.records_separately() || !changed.contains(&alone.video) {
        return Ok(());
    }
    let card = card_to_ask(&alone, encoders, output);
    try_videos(&alone, card, std::slice::from_ref(&alone.video), accepts)
}

// A recording changed alone is made beside the replay: the answer comes from the card of the replay.
fn card_to_ask<'a>(
    config: &EngineConfig,
    encoders: &'a [EncoderInfo],
    output: Option<&'a AdapterInfo>,
) -> Option<&'a AdapterInfo> {
    let codec = config.video.codec;
    let makes =
        |card: &AdapterInfo| pick_encoder(encoders, codec, EncoderChoice::Device(card.id)).is_ok();
    match stand_in(encoders, codec) {
        Some(other)
            if config.video.encoder == EncoderChoice::Auto && !output.is_some_and(makes) =>
        {
            Some(other)
        }
        _ => output,
    }
}

// One card has to make both videos, except one no card made before: the processor takes it and says so.
fn try_videos(
    config: &EngineConfig,
    output: Option<&AdapterInfo>,
    changed: &[VideoSettings],
    mut accepts: impl FnMut(EncoderChoice, &VideoSettings) -> Result<()>,
) -> Result<()> {
    let output = output.filter(|card| !card.is_default);
    let both = [config.video.clone(), config.record_video()];
    let videos = match output {
        Some(_) if config.records_separately() => &both[..],
        Some(_) => &both[..1],
        None => changed,
    };
    let mut made_together = |videos: &[&VideoSettings]| {
        try_capture_route(config.video.encoder, output, false, |choice| {
            videos.iter().try_for_each(|video| accepts(choice, video))
        })
    };
    let videos: Vec<_> = videos.iter().collect();
    let Err(refused) = made_together(&videos) else {
        return Ok(());
    };
    let mut possible = videos.clone();
    possible.retain(|video| changed.contains(video) || made_together(&[video]).is_ok());
    if possible.len() == videos.len() {
        return Err(refused);
    }
    made_together(&possible)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        AdapterId, AdapterLocation, AppTrack, OutputResolution, RecordVideo, VideoCodec,
        VideoQuality,
    };
    use crate::engine::audio_sources;
    use crate::error::EngineError;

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

    fn screen_card() -> AdapterInfo {
        AdapterInfo {
            id: AdapterId {
                vendor: 1,
                device: 2,
                subsystem: 3,
                location: AdapterLocation::Pci([1, 0, 0]),
            },
            name: "Screen".into(),
            is_default: false,
        }
    }

    #[test]
    fn a_window_tries_its_output_before_falling_back_to_the_default_card() {
        let card = screen_card();
        let mut config = config();
        config.capture = crate::config::CaptureTarget::Window {
            exe_name: "game.exe".into(),
            title_hint: None,
        };
        let mut tried = Vec::new();
        try_videos(
            &config,
            Some(&card),
            std::slice::from_ref(&config.video),
            |choice, _| {
                tried.push(choice);
                if choice == EncoderChoice::Auto {
                    Ok(())
                } else {
                    Err(EngineError::AdapterUnavailable)
                }
            },
        )
        .expect("fallback");
        assert_eq!(tried, [EncoderChoice::Device(card.id), EncoderChoice::Auto]);
    }

    fn with_its_own_recording() -> EngineConfig {
        let mut config = config();
        config.video.encoder = EncoderChoice::Auto;
        config.video.codec = VideoCodec::Av1;
        config.record.video = Some(RecordVideo {
            codec: VideoCodec::H264,
            ..RecordVideo::from_video(&config.video)
        });
        config
    }

    #[test]
    fn a_card_that_makes_the_recording_alone_does_not_take_the_replay() {
        let (config, card) = (with_its_own_recording(), screen_card());
        let mut asked = Vec::new();
        let answer = try_videos(
            &config,
            Some(&card),
            &[config.record_video()],
            |choice, video| {
                asked.push((choice, video.codec));
                match (choice, video.codec) {
                    (EncoderChoice::Device(_), VideoCodec::Av1) => Ok(()),
                    (EncoderChoice::Device(_), codec) => Err(EngineError::OutputUnsupported {
                        codec,
                        width: 2560,
                        height: 1440,
                        fps: 240,
                    }),
                    (_, VideoCodec::Av1) => Err(EngineError::CodecUnavailable(VideoCodec::Av1)),
                    _ => Ok(()),
                }
            },
        );
        let told = answer.expect_err("no card makes both");
        assert!(
            matches!(told, EngineError::OutputUnsupported { .. }),
            "{told}"
        );
        let screen = EncoderChoice::Device(card.id);
        let expected = [
            (screen, VideoCodec::Av1),
            (screen, VideoCodec::H264),
            (EncoderChoice::Auto, VideoCodec::Av1),
        ];
        assert_eq!(asked[..3], expected);
    }

    #[test]
    fn a_change_is_asked_to_the_card_that_opens_the_replay() {
        let other = screen_card();
        let mut default = AdapterInfo {
            is_default: true,
            ..screen_card()
        };
        default.id.device += 1;
        let mut third = screen_card();
        third.id.device += 2;
        let of = |card: &AdapterInfo, codec| EncoderInfo {
            adapter: Some(card.clone()),
            name: String::new(),
            description: String::new(),
            codec,
            hardware: true,
            failure: None,
        };
        let encoders = [
            of(&default, VideoCodec::H264),
            of(&other, VideoCodec::H264),
            of(&other, VideoCodec::Av1),
            of(&third, VideoCodec::H264),
        ];
        let mut config = with_its_own_recording();
        for screen in [None, Some(&default), Some(&third), Some(&other)] {
            assert_eq!(card_to_ask(&config, &encoders, screen), Some(&other));
        }
        config.video.codec = VideoCodec::H264;
        for screen in [None, Some(&default), Some(&third)] {
            assert_eq!(card_to_ask(&config, &encoders, screen), screen);
        }
        config.video.codec = VideoCodec::Av1;
        config.video.encoder = EncoderChoice::Hardware;
        assert_eq!(card_to_ask(&config, &encoders, None), None);

        let config = with_its_own_recording();
        let recording = config.record_video();
        let asked_for = |changed: &VideoSettings, default_makes: bool| {
            let mut asked = Vec::new();
            let changed = std::slice::from_ref(changed);
            let answer = try_change(&config, &encoders, None, changed, |choice, video| {
                asked.push((choice, video.codec));
                let refused = choice == EncoderChoice::Auto && !default_makes;
                (!refused)
                    .then_some(())
                    .ok_or(EngineError::NoHardwareEncoder)
            });
            (asked, answer.is_ok())
        };
        let on_the_other = EncoderChoice::Device(other.id);
        let both = [
            (on_the_other, VideoCodec::Av1),
            (on_the_other, VideoCodec::H264),
        ];
        let alone = [&both[..], &[(EncoderChoice::Auto, VideoCodec::H264)]].concat();
        assert_eq!(asked_for(&recording, true), (alone.clone(), true));
        assert_eq!(asked_for(&recording, false), (alone, false));
        assert_eq!(asked_for(&config.video, false), (both.to_vec(), true));
    }

    #[test]
    fn one_card_is_only_asked_for_what_changes() {
        let config = with_its_own_recording();
        let default = AdapterInfo {
            is_default: true,
            ..screen_card()
        };
        for output in [None, Some(&default)] {
            let mut asked = Vec::new();
            try_videos(
                &config,
                output,
                &[config.record_video()],
                |choice, video| {
                    asked.push((choice, video.codec));
                    Ok(())
                },
            )
            .expect("accepted");
            assert_eq!(asked, [(EncoderChoice::Auto, VideoCodec::H264)]);
        }
    }

    #[test]
    fn a_video_no_card_makes_only_stops_its_own_change() {
        let (config, card) = (with_its_own_recording(), screen_card());
        let (width, height) = (5120, 1440);
        let refusals: [fn(VideoCodec, u32, u32) -> EngineError; 3] = [
            |codec, width, height| EngineError::OutputTooLarge {
                codec,
                limit: 4096,
                width,
                height,
            },
            |codec, _, _| EngineError::CodecUnavailable(codec),
            |codec, width, height| EngineError::OutputUnsupported {
                codec,
                width,
                height,
                fps: 240,
            },
        ];
        let [replay, recording] = [config.video.clone(), config.record_video()];
        for refusal in refusals {
            for (stuck, other) in [(&recording, &replay), (&replay, &recording)] {
                let answer = |changed: &VideoSettings| {
                    let changed = [changed.clone()];
                    try_videos(&config, Some(&card), &changed, |_, video| {
                        if video.codec == stuck.codec {
                            Err(refusal(video.codec, width, height))
                        } else {
                            Ok(())
                        }
                    })
                };
                assert!(answer(other).is_ok(), "{:?} is stuck", stuck.codec);
                assert!(answer(stuck).is_err());
            }
        }
    }

    #[test]
    fn a_change_is_accepted_when_one_card_makes_all_that_a_card_can_make() {
        let (config, card) = (with_its_own_recording(), screen_card());
        let [replay, recording] = [config.video.clone(), config.record_video()];
        for made in 0..16_u8 {
            let makes = |other_card: bool, video: &VideoSettings| {
                let bit = u8::from(other_card) * 2 + u8::from(video.codec == recording.codec);
                made & (1 << bit) != 0
            };
            let one_card_makes = |videos: &[&VideoSettings]| {
                [false, true].map(|card| videos.iter().all(|video| makes(card, video)))
                    != [false; 2]
            };
            for changed in [vec![&replay], vec![&recording], vec![&replay, &recording]] {
                let wanted: Vec<_> = [&replay, &recording]
                    .into_iter()
                    .filter(|video| changed.contains(video) || one_card_makes(&[video]))
                    .collect();
                let owned: Vec<_> = changed.iter().map(|video| (*video).clone()).collect();
                let answer = try_videos(&config, Some(&card), &owned, |choice, video| {
                    makes(choice == EncoderChoice::Auto, video)
                        .then_some(())
                        .ok_or(EngineError::CodecUnavailable(video.codec))
                });
                assert_eq!(answer.is_ok(), one_card_makes(&wanted), "{made:04b}");
            }
        }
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

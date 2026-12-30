mod adapter;
mod audio;
mod capabilities;
mod convert;
mod d3d11;
mod hdr;
mod log;
mod mf;
mod packet;
mod readback;
mod route;
mod shader;
mod shrink;
pub mod threads;
mod thumbnail;
mod video;

use std::ffi::CStr;

use rsmpeg::avcodec::AVCodec;
use rsmpeg::ffi;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

pub use adapter::AdapterInfo;
pub(crate) use adapter::{adapter_by_luid, adapters, capture_device, card_name, device_id};
pub use audio::SoundEncoder;
pub use capabilities::{EncoderTarget, Finding, FormatCapability, probe_formats};
pub use convert::{GpuConverter, Size, fit_rect, output_size};
use d3d11::release_memory;
pub use d3d11::{create_device, frame_texture, render_texture, staging_texture};
pub(crate) use d3d11::{create_playback_device, ffmpeg_error, gpu_error, hw_device_context};
pub use hdr::HdrToSdr;
pub use log::route_ffmpeg_logs;
#[cfg(test)]
pub(crate) use readback::tests::warp_device;
pub use readback::{FrameConverter, SystemConverter};
pub(crate) use readback::{scaler, set_bt709_ranges};
pub use route::stand_in;
pub(crate) use route::{or_on_a_stand_in, try_capture_route};
pub use shader::{blob_bytes, compile_shader};
pub(crate) use shrink::Shrinker;
pub use thumbnail::{THUMBNAIL_WIDTH, encode_jpeg, encode_png_rgba, write_thumbnail};
pub use video::{
    SOFTWARE_ENCODERS, SystemFrameEncoder, VideoEncoder, VideoEncoderSettings, is_software_encoder,
    svt_preset, system_pixel_format,
};

use crate::config::{EncoderChoice, VideoCodec};
use crate::error::{EngineError, Result};

const PROBE_SIZE: Size = Size::new(1280, 720);
const PROBE_FPS: u32 = 60;
const PROBE_FRAMES: i64 = 5;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EncoderInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter: Option<AdapterInfo>,
    pub name: String,
    pub description: String,
    pub codec: VideoCodec,
    pub hardware: bool,
    pub failure: Option<String>,
}

impl EncoderInfo {
    pub fn on_device(&self, choice: EncoderChoice) -> bool {
        match choice {
            EncoderChoice::Device(id) => self.adapter.as_ref().is_some_and(|card| card.id == id),
            _ => self.adapter.as_ref().is_none_or(|card| card.is_default),
        }
    }

    pub fn is_available(&self) -> bool {
        self.failure.is_none()
    }
}

pub fn ffmpeg_version() -> String {
    route_ffmpeg_logs();
    // SAFETY: av_version_info returns a static NUL-terminated string owned by libavutil.
    unsafe { CStr::from_ptr(ffi::av_version_info()) }
        .to_string_lossy()
        .into_owned()
}

pub fn video_encoders() -> Result<Vec<EncoderInfo>> {
    let device = create_device()?;
    let encoders = probed(&device, |_, _| true).collect();
    release_memory(&device);
    Ok(encoders)
}

// Capture can use every card. File operations still use the default one.
pub fn capture_encoders() -> Result<Vec<EncoderInfo>> {
    let device = create_device()?;
    let cards = device_id(&device).and_then(|default| Ok((default, adapters()?)));
    let mut encoders: Vec<_> = probed(&device, |_, _| true).collect();
    release_memory(&device);
    let (default, cards) = match cards {
        Ok(cards) => cards,
        Err(error) => {
            tracing::warn!(%error, "graphics cards not listed: only the default one is offered");
            return Ok(encoders);
        }
    };
    for (mut card, adapter) in cards {
        if card.id == default {
            card.is_default = true;
            for encoder in encoders
                .iter_mut()
                .filter(|e| e.hardware && e.adapter.is_none())
            {
                encoder.adapter = Some(card.clone());
            }
            continue;
        }
        let device = match d3d11::device_with(Some(&adapter), Default::default()) {
            Ok(device) => device,
            Err(error) => {
                tracing::warn!(%error, card = %card.name, "graphics card left out");
                continue;
            }
        };
        encoders.extend(probed(&device, |_, hardware| hardware).map(|mut encoder| {
            encoder.adapter = Some(card.clone());
            encoder
        }));
        release_memory(&device);
    }
    Ok(encoders)
}

// Opening them all costs a start half a second: the others only matter when no wanted one works.
pub(crate) fn working_encoder(codec: VideoCodec, choice: EncoderChoice) -> Result<EncoderInfo> {
    let device = capture_device(choice)?;
    let on_card = choice != EncoderChoice::Cpu;
    let working = probed(&device, |kind, hardware| {
        kind == codec && hardware == on_card
    })
    .find(EncoderInfo::is_available);
    release_memory(&device);
    match working {
        Some(encoder) => Ok(encoder),
        None if matches!(choice, EncoderChoice::Device(_)) => second_try_on_the_card(codec, choice),
        None => {
            let encoders = video_encoders()?;
            let encoder = pick_encoder(&encoders, codec, choice).cloned()?;
            if on_card && !encoder.hardware {
                tell_failures(encoders.iter().filter(|encoder| encoder.hardware));
            }
            tell_another_codec(codec, &encoder);
            Ok(encoder)
        }
    }
}

// A card that Windows was waking up may answer now. Otherwise, says what it lacks.
fn second_try_on_the_card(codec: VideoCodec, choice: EncoderChoice) -> Result<EncoderInfo> {
    let device = capture_device(choice)?;
    let encoders: Vec<_> = probed(&device, |_, hardware| hardware).collect();
    release_memory(&device);
    tell_failures(encoders.iter());
    encoder_or_refusal(codec, encoders)
}

fn encoder_or_refusal(codec: VideoCodec, on_the_card: Vec<EncoderInfo>) -> Result<EncoderInfo> {
    let refused = refusal(codec, &on_the_card);
    let mut encoders = on_the_card.into_iter();
    encoders
        .find(|encoder| encoder.codec == codec && encoder.is_available())
        .ok_or(refused)
}

pub(crate) fn tell_failures<'a>(encoders: impl Iterator<Item = &'a EncoderInfo>) {
    for encoder in encoders {
        let failure = encoder.failure.as_deref().unwrap_or("none");
        tracing::warn!(encoder = %encoder.name, failure, "encoder of the graphics card");
    }
}

fn refusal(codec: VideoCodec, on_the_card: &[EncoderInfo]) -> EngineError {
    if on_the_card.iter().any(EncoderInfo::is_available) {
        EngineError::CodecUnavailable(codec)
    } else {
        EngineError::AdapterUnavailable
    }
}

fn probed(
    device: &ID3D11Device,
    wanted: impl Fn(VideoCodec, bool) -> bool,
) -> impl Iterator<Item = EncoderInfo> {
    let hardware = AVCodec::iterate()
        .filter(|codec| accepts_d3d11_frames(codec))
        .filter_map(|codec| Some((video_codec(&codec)?, codec, true)));
    let software = SOFTWARE_ENCODERS.iter().filter_map(|(name, kind)| {
        let codec = AVCodec::find_encoder_by_name(&std::ffi::CString::new(*name).ok()?)?;
        Some((*kind, codec, false))
    });
    hardware
        .chain(software)
        .filter(move |(kind, _, hardware)| wanted(*kind, *hardware))
        .map(|(kind, codec, hardware)| {
            let name = codec.name().to_string_lossy().into_owned();
            let (outcome, logs) =
                log::with_captured_errors(|| probe_encoder(device, &name, PROBE_SIZE, PROBE_FPS));
            EncoderInfo {
                adapter: None,
                description: codec.long_name().to_string_lossy().into_owned(),
                codec: kind,
                hardware,
                failure: outcome.err().map(|error| failure_reason(&error, &logs)),
                name,
            }
        })
}

// A file is always written in its codec, on the processor when the card can not.
pub(crate) fn pick_encoder_for_file(
    encoders: &[EncoderInfo],
    codec: VideoCodec,
) -> Result<&EncoderInfo> {
    let encoder = pick_encoder(encoders, codec, EncoderChoice::Auto)
        .or_else(|_| pick_encoder(encoders, codec, EncoderChoice::Cpu))?;
    tell_another_codec(codec, encoder);
    Ok(encoder)
}

pub fn pick_encoder(
    encoders: &[EncoderInfo],
    codec: VideoCodec,
    choice: EncoderChoice,
) -> Result<&EncoderInfo> {
    let available = |hardware: bool| {
        encoders.iter().filter(move |encoder| {
            encoder.hardware == hardware && encoder.is_available() && encoder.on_device(choice)
        })
    };
    let hardware = match choice {
        EncoderChoice::Hardware | EncoderChoice::Device(_) => true,
        EncoderChoice::Cpu => false,
        EncoderChoice::Auto => available(true).next().is_some(),
    };
    if available(hardware).next().is_none() {
        if matches!(choice, EncoderChoice::Device(_)) {
            return Err(EngineError::AdapterUnavailable);
        }
        return Err(if hardware {
            EngineError::NoHardwareEncoder
        } else {
            EngineError::NoVideoEncoder
        });
    }
    if let Some(encoder) = available(hardware).find(|encoder| encoder.codec == codec) {
        return Ok(encoder);
    }
    if hardware {
        return Err(EngineError::CodecUnavailable(codec));
    }
    let fallback = available(false)
        .next()
        .ok_or(EngineError::CodecUnavailable(codec))?;
    Ok(fallback)
}

fn tell_another_codec(wanted: VideoCodec, encoder: &EncoderInfo) {
    if encoder.codec != wanted {
        tracing::warn!(
            wanted = wanted.label(),
            encoder = %encoder.name,
            "codec not available on the processor: another CPU encoder"
        );
    }
}

// Measured on Windows 11, with the threads each encoder is given.
pub fn processor_encoder_bytes(codec: VideoCodec, size: Size, fps: u32) -> u64 {
    let pixels = u64::from(size.width) * u64::from(size.height);
    match codec {
        VideoCodec::H264 if mf::mf_worker_threads(size, fps) == 2 => 25_000_000 + 70 * pixels,
        VideoCodec::H264 => 40_000_000 + 84 * pixels,
        VideoCodec::Av1 => 25_000_000 + 57 * pixels,
        VideoCodec::Hevc => 0,
    }
}

pub fn max_output_side(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::H264 => 4096,
        VideoCodec::Hevc | VideoCodec::Av1 => 8192,
    }
}

pub fn check_output_size(codec: VideoCodec, size: Size) -> Result<()> {
    let limit = max_output_side(codec);
    if size.width > limit || size.height > limit {
        return Err(EngineError::OutputTooLarge {
            codec,
            limit,
            width: size.width,
            height: size.height,
        });
    }
    Ok(())
}

pub fn try_output(
    encoders: &[EncoderInfo],
    codec: VideoCodec,
    choice: EncoderChoice,
    size: Size,
    fps: u32,
) -> Result<()> {
    check_output_size(codec, size)?;
    probe_output(encoders, codec, choice, size, fps)
}

pub(crate) fn try_on_card(
    codec: VideoCodec,
    choice: EncoderChoice,
    size: Size,
    fps: u32,
) -> Result<()> {
    check_output_size(codec, size)?;
    try_encoder(&working_encoder(codec, choice)?, choice, size, fps)
}

pub fn probe_output(
    encoders: &[EncoderInfo],
    codec: VideoCodec,
    choice: EncoderChoice,
    size: Size,
    fps: u32,
) -> Result<()> {
    try_encoder(pick_encoder(encoders, codec, choice)?, choice, size, fps)
}

fn try_encoder(encoder: &EncoderInfo, choice: EncoderChoice, size: Size, fps: u32) -> Result<()> {
    let device = capture_device(choice)?;
    let (outcome, logs) =
        log::with_captured_errors(|| probe_encoder(&device, &encoder.name, size, fps));
    release_memory(&device);
    outcome.map_err(|error| {
        // SAFETY: a read-only query on a live device.
        let card_lost = unsafe { device.GetDeviceRemovedReason() }.err();
        tracing::warn!(
            encoder = %encoder.name,
            width = size.width,
            height = size.height,
            fps,
            reason = %failure_reason(&error, &logs),
            ?card_lost,
            "video output refused by the encoder"
        );
        if card_lost.is_some() {
            return EngineError::AdapterUnavailable;
        }
        EngineError::OutputUnsupported {
            codec: encoder.codec,
            width: size.width,
            height: size.height,
            fps,
        }
    })
}

fn failure_reason(error: &EngineError, logs: &[String]) -> String {
    logs.first()
        .map(|line| {
            line.split_once("] ")
                .map_or(line.as_str(), |(_, text)| text)
        })
        .map_or_else(|| error.to_string(), str::to_owned)
}

fn accepts_d3d11_frames(codec: &AVCodec) -> bool {
    // SAFETY: the codec comes from av_codec_iterate and lives for the whole program.
    let is_encoder = unsafe { ffi::av_codec_is_encoder(codec.as_ptr()) } != 0;
    is_encoder
        && codec.type_ == ffi::AVMEDIA_TYPE_VIDEO
        && (0..)
            .map_while(|index| codec.hw_config(index))
            .any(|config| {
                matches!(config.pix_fmt, ffi::AV_PIX_FMT_D3D11 | ffi::AV_PIX_FMT_QSV)
                    && config.methods & ffi::AV_CODEC_HW_CONFIG_METHOD_HW_FRAMES_CTX != 0
            })
}

fn video_codec(codec: &AVCodec) -> Option<VideoCodec> {
    codec_of_id(codec.id)
}

pub fn codec_of_id(id: ffi::AVCodecID) -> Option<VideoCodec> {
    match id {
        ffi::AV_CODEC_ID_H264 => Some(VideoCodec::H264),
        ffi::AV_CODEC_ID_HEVC => Some(VideoCodec::Hevc),
        ffi::AV_CODEC_ID_AV1 => Some(VideoCodec::Av1),
        _ => None,
    }
}

fn probe_encoder(device: &ID3D11Device, name: &str, size: Size, fps: u32) -> Result<()> {
    let source = render_texture(device, PROBE_SIZE, DXGI_FORMAT_B8G8R8A8_UNORM)?;
    let mut encoder = VideoEncoder::open(
        device,
        &VideoEncoderSettings {
            encoder: name.to_owned(),
            size,
            fps,
            bitrate_kbps: 5_000,
            keyframe_interval_secs: 1.0,
        },
    )?;
    let mut converter = FrameConverter::new(device, PROBE_SIZE, size, fps, &encoder)?;
    let mut packets = 0;
    let mut count = |_| {
        packets += 1;
        Ok(())
    };
    for pts in 0..PROBE_FRAMES {
        let mut frame = encoder.acquire_frame()?;
        converter.convert(&source, &mut frame)?;
        encoder.encode(frame, pts, &mut count)?;
    }
    encoder.finish(&mut count)?;
    if packets == 0 {
        return Err(EngineError::Encoder(format!("{name} produced no image")));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn plain_image(colour: [u8; 3], width: i32, height: i32) -> rsmpeg::avutil::AVFrame {
    let mut frame = rsmpeg::avutil::AVFrame::new();
    frame.set_width(width);
    frame.set_height(height);
    frame.set_format(rsmpeg::ffi::AV_PIX_FMT_YUV420P);
    frame.alloc_buffer().expect("buffer");
    for (plane, value) in colour.into_iter().enumerate() {
        let rows = if plane == 0 { height } else { height / 2 };
        let bytes = rows as usize * frame.linesize[plane] as usize;
        // SAFETY: the plane holds `rows` lines of `linesize` bytes.
        unsafe { frame.data[plane].write_bytes(value, bytes) };
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoder(name: &str, codec: VideoCodec, hardware: bool, works: bool) -> EncoderInfo {
        EncoderInfo {
            adapter: None,
            name: name.into(),
            description: String::new(),
            codec,
            hardware,
            failure: (!works).then(|| "échec".into()),
        }
    }

    #[test]
    fn a_card_that_is_gone_is_said_instead_of_encoding_elsewhere() {
        use crate::config::{AdapterId, AdapterLocation};
        let gone = EncoderChoice::Device(AdapterId {
            vendor: 0xFFFF,
            device: 0xFFFF,
            subsystem: 0,
            location: AdapterLocation::Pci([255, 31, 7]),
        });
        let refused = working_encoder(VideoCodec::H264, gone).expect_err("no such card");
        assert!(matches!(refused, EngineError::AdapterUnavailable));
    }

    #[test]
    fn a_card_without_the_codec_is_not_said_to_be_missing() {
        let refused = |encoders: &[EncoderInfo]| {
            let error = refusal(VideoCodec::Av1, encoders);
            error.localized().code
        };
        let on_card = |codec, works| encoder("card", codec, true, works);
        assert_eq!(refused(&[]), "adapter_unavailable");
        let none = [
            on_card(VideoCodec::H264, false),
            on_card(VideoCodec::Av1, false),
        ];
        assert_eq!(refused(&none), "adapter_unavailable");
        let another = [
            on_card(VideoCodec::H264, true),
            on_card(VideoCodec::Av1, false),
        ];
        assert_eq!(refused(&another), "codec_unavailable");
    }

    #[test]
    fn a_second_try_only_takes_the_codec_asked_from_an_encoder_that_works() {
        let answer = |h264, av1| {
            let on_the_card = vec![
                encoder("h264", VideoCodec::H264, true, h264),
                encoder("av1", VideoCodec::Av1, true, av1),
            ];
            encoder_or_refusal(VideoCodec::Av1, on_the_card)
                .map(|encoder| encoder.name)
                .map_err(|error| error.localized().code)
        };
        assert_eq!(answer(true, true), Ok("av1".into()));
        assert_eq!(answer(true, false), Err("codec_unavailable"));
        assert_eq!(answer(false, false), Err("adapter_unavailable"));
    }

    #[test]
    fn listing_every_card_does_not_change_what_a_generic_choice_takes() {
        let (all, default) = (capture_encoders(), video_encoders());
        let (all, default) = (all.expect("cards"), default.expect("default card"));
        for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
            for choice in [
                EncoderChoice::Auto,
                EncoderChoice::Hardware,
                EncoderChoice::Cpu,
            ] {
                let expected = picked(&default, codec, choice);
                assert_eq!(
                    picked(&all, codec, choice),
                    expected,
                    "{codec:?} {choice:?}"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires a working hardware encoder"]
    fn capture_devices_reopen_on_the_card_that_passed_the_probe() {
        let encoders = capture_encoders().expect("enumerate capture encoders");
        assert!(encoders.iter().any(|e| e.hardware && e.is_available()));
        let mut default = Vec::new();
        let cards = encoders.iter().filter_map(|e| e.adapter.as_ref());
        default.extend(cards.filter(|card| card.is_default).map(|card| card.id));
        default.dedup();
        assert!(default.len() <= 1, "{default:?}");
        for encoder in encoders.iter().filter(|e| e.is_available()) {
            let Some(card) = &encoder.adapter else {
                assert!(!encoder.hardware);
                println!("software {}", encoder.name);
                continue;
            };
            let choice = EncoderChoice::Device(card.id);
            let device = capture_device(choice).expect("reopen adapter");
            assert_eq!(adapter::device_id(&device).expect("id"), card.id);
            release_memory(&device);
            let picked = pick_encoder(&encoders, encoder.codec, choice).expect("pick");
            let started = working_encoder(encoder.codec, choice).expect("start");
            assert_eq!(picked.name, started.name);
            println!(
                "{} default {}, {}",
                card.name, card.is_default, started.name
            );
        }
    }

    #[test]
    fn pinned_cards_never_borrow_a_codec_or_fall_back_to_another_card() {
        use crate::config::{AdapterId, AdapterLocation};
        let card = |bus| AdapterInfo {
            id: AdapterId {
                vendor: 0x8086,
                device: 1,
                subsystem: 0,
                location: AdapterLocation::Pci([bus, 0, 0]),
            },
            name: "Same model".into(),
            is_default: bus == 1,
        };
        let on = |bus, codec| EncoderInfo {
            adapter: Some(card(bus)),
            ..encoder("qsv", codec, true, true)
        };
        let entries = [
            on(2, VideoCodec::Hevc),
            on(1, VideoCodec::H264),
            encoder("h264_mf", VideoCodec::H264, false, true),
        ];
        let chosen = EncoderChoice::Device(card(2).id);
        assert_eq!(
            pick_encoder(&entries, VideoCodec::Hevc, chosen)
                .expect("chosen")
                .adapter,
            Some(card(2))
        );
        assert_eq!(
            picked(&entries, VideoCodec::H264, chosen),
            "codec_unavailable"
        );
        assert_eq!(
            picked(&entries, VideoCodec::Hevc, EncoderChoice::Auto),
            "codec_unavailable"
        );
        assert_eq!(
            picked(&entries[1..], VideoCodec::H264, chosen),
            "adapter_unavailable"
        );
        let restored: EncoderChoice =
            serde_json::from_value(serde_json::to_value(chosen).expect("save")).expect("load");
        assert_eq!(restored, chosen);
        for old in ["auto", "hardware", "cpu"] {
            let loaded: EncoderChoice = serde_json::from_value(old.into()).expect("legacy");
            assert_eq!(serde_json::to_value(loaded).expect("save legacy"), old);
        }
    }

    #[test]
    fn the_encoder_of_a_start_is_the_one_every_encoder_would_give() {
        let encoders = video_encoders().expect("encoders");
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            for choice in [
                EncoderChoice::Auto,
                EncoderChoice::Hardware,
                EncoderChoice::Cpu,
            ] {
                let started = match working_encoder(codec, choice) {
                    Ok(encoder) => encoder.name,
                    Err(error) => error.localized().code.to_owned(),
                };
                let expected = picked(&encoders, codec, choice);
                assert_eq!(started, expected, "{codec:?} {choice:?}");
            }
        }
    }

    fn picked(encoders: &[EncoderInfo], codec: VideoCodec, choice: EncoderChoice) -> String {
        match pick_encoder(encoders, codec, choice) {
            Ok(encoder) => encoder.name.clone(),
            Err(error) => error.localized().code.to_owned(),
        }
    }

    #[test]
    fn more_threads_take_more_memory() {
        let size = Size::new(1920, 1080);
        let bytes = |fps| processor_encoder_bytes(VideoCodec::H264, size, fps);
        assert!(bytes(60) < bytes(61));
    }

    #[test]
    fn auto_prefers_the_graphics_card_and_falls_back_to_the_processor() {
        let gpu = [
            encoder("h264_nvenc", VideoCodec::H264, true, true),
            encoder("h264_mf", VideoCodec::H264, false, true),
            encoder("libsvtav1", VideoCodec::Av1, false, true),
        ];
        assert_eq!(
            picked(&gpu, VideoCodec::H264, EncoderChoice::Auto),
            "h264_nvenc"
        );
        assert_eq!(
            picked(&gpu, VideoCodec::H264, EncoderChoice::Cpu),
            "h264_mf"
        );
        assert_eq!(
            picked(&gpu, VideoCodec::Av1, EncoderChoice::Auto),
            "codec_unavailable"
        );
        let no_gpu = [
            encoder("h264_nvenc", VideoCodec::H264, true, false),
            encoder("h264_mf", VideoCodec::H264, false, true),
            encoder("libsvtav1", VideoCodec::Av1, false, true),
        ];
        assert_eq!(
            picked(&no_gpu, VideoCodec::H264, EncoderChoice::Auto),
            "h264_mf"
        );
        assert_eq!(
            picked(&no_gpu, VideoCodec::Av1, EncoderChoice::Auto),
            "libsvtav1"
        );
        assert_eq!(
            picked(&no_gpu, VideoCodec::H264, EncoderChoice::Hardware),
            "no_hardware_encoder"
        );
        assert_eq!(
            picked(&no_gpu, VideoCodec::Hevc, EncoderChoice::Auto),
            "h264_mf"
        );
    }

    #[test]
    fn without_media_foundation_h264_falls_back_to_svt_av1() {
        let n_edition = [
            encoder("h264_nvenc", VideoCodec::H264, true, false),
            encoder("h264_mf", VideoCodec::H264, false, false),
            encoder("libsvtav1", VideoCodec::Av1, false, true),
        ];
        assert_eq!(
            picked(&n_edition, VideoCodec::H264, EncoderChoice::Auto),
            "libsvtav1"
        );
        assert_eq!(
            picked(&n_edition, VideoCodec::H264, EncoderChoice::Cpu),
            "libsvtav1"
        );
        let mf_missing = [encoder("libsvtav1", VideoCodec::Av1, false, true)];
        assert_eq!(
            picked(&mf_missing, VideoCodec::H264, EncoderChoice::Auto),
            "libsvtav1"
        );
        assert_eq!(
            picked(&n_edition, VideoCodec::H264, EncoderChoice::Hardware),
            "no_hardware_encoder"
        );
    }

    #[test]
    fn nothing_that_works_is_reported_as_no_encoder_at_all() {
        let none = [
            encoder("h264_nvenc", VideoCodec::H264, true, false),
            encoder("h264_mf", VideoCodec::H264, false, false),
        ];
        assert_eq!(
            picked(&none, VideoCodec::H264, EncoderChoice::Auto),
            "no_video_encoder"
        );
        assert_eq!(
            picked(&none, VideoCodec::H264, EncoderChoice::Cpu),
            "no_video_encoder"
        );
    }

    #[test]
    fn h264_accepts_exactly_4096_and_refuses_wider() {
        assert!(check_output_size(VideoCodec::H264, Size::new(4096, 2160)).is_ok());
        assert!(check_output_size(VideoCodec::H264, Size::new(4098, 1152)).is_err());
        assert!(check_output_size(VideoCodec::H264, Size::new(1080, 4098)).is_err());
    }

    #[test]
    fn super_ultrawide_native_needs_hevc_or_av1() {
        let size = Size::new(5120, 1440);
        assert!(check_output_size(VideoCodec::H264, size).is_err());
        assert!(check_output_size(VideoCodec::Hevc, size).is_ok());
        assert!(check_output_size(VideoCodec::Av1, size).is_ok());
        assert!(check_output_size(VideoCodec::Hevc, Size::new(8194, 2160)).is_err());
    }

    #[test]
    fn refusal_names_the_codec_and_the_size() {
        let message = check_output_size(VideoCodec::H264, Size::new(5120, 1440))
            .expect_err("5120 px exceeds the H.264 limit")
            .to_string();
        assert!(message.contains("H.264"), "{message}");
        assert!(message.contains("5120×1440"), "{message}");
    }
}

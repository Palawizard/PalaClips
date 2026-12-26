//! Detailed queries run outside the recording process. A codec's advertised
//! input formats are candidates only. Read chroma and depth from decoded output.
use std::ffi::CString;

use rsmpeg::avcodec::{AVCodec, AVCodecContext};
use rsmpeg::avutil::{AVFrame, AVHWDeviceContext, ra};
use rsmpeg::ffi;
use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use super::video::SystemInput;
use super::{
    EncoderInfo, Size, SystemFrameEncoder, accepts_d3d11_frames, capture_device, ffmpeg_error,
    hw_device_context, is_software_encoder, route_ffmpeg_logs, system_pixel_format, video_codec,
};
use crate::config::{AdapterId, EncoderChoice, VideoCodec};
use crate::decode;
use crate::error::{EngineError, Result};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncoderTarget {
    pub adapter: Option<AdapterId>,
    pub name: String,
    pub codec: VideoCodec,
}

impl EncoderTarget {
    pub fn for_encoder(encoder: &EncoderInfo) -> Option<Self> {
        if !encoder.is_available() {
            return None;
        }
        Some(Self {
            adapter: if encoder.hardware {
                Some(encoder.adapter.as_ref()?.id)
            } else {
                None
            },
            name: encoder.name.clone(),
            codec: encoder.codec,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatCapability {
    pub chroma: String,
    pub depth: i32,
    // Independent axis limits, not a promise that their product fits.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub full_frame: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    chroma: &'static str,
    depth: i32,
}

fn layout(format: ffi::AVPixelFormat) -> Option<Layout> {
    // SAFETY: FFmpeg returns a process-lifetime descriptor or null.
    let desc = unsafe { ffi::av_pix_fmt_desc_get(format).as_ref()? };
    if desc.nb_components < 3 || desc.flags & u64::from(ffi::AV_PIX_FMT_FLAG_RGB) != 0 {
        return None;
    }
    let chroma = match (desc.log2_chroma_w, desc.log2_chroma_h) {
        (1, 1) => "4:2:0",
        (1, 0) => "4:2:2",
        (0, 0) => "4:4:4",
        _ => return None,
    };
    Some(Layout {
        chroma,
        depth: desc.comp[0].depth,
    })
}

struct Probe<'a> {
    name: &'a str,
    device: Option<ID3D11Device>,
}

impl Probe<'_> {
    fn hardware(&self) -> Result<Option<AVHWDeviceContext>> {
        let Some(device) = &self.device else {
            return Ok(None);
        };
        let mut context = hw_device_context(device)?;
        if self.name.ends_with("_qsv") {
            context = context
                .create_derived(ffi::AV_HWDEVICE_TYPE_QSV)
                .map_err(ffmpeg_error)?;
        }
        Ok(Some(context))
    }

    fn sample(&self, format: ffi::AVPixelFormat, size: Size) -> Result<Layout> {
        let time_base = ra(1, 30);
        let mut encoder = SystemFrameEncoder::with_input(
            self.name,
            size,
            time_base,
            ra(30, 1),
            5_000,
            SystemInput {
                format,
                device: self.hardware()?,
            },
        )?;
        let mut frame = AVFrame::new();
        frame.set_width(size.width as i32);
        frame.set_height(size.height as i32);
        frame.set_format(format);
        frame.alloc_buffer().map_err(ffmpeg_error)?;
        let strides = frame.linesize.map(|stride| stride as isize);
        // SAFETY: alloc_buffer allocated these planes for exactly this size and format.
        let status = unsafe {
            ffi::av_image_fill_black(
                frame.data.as_ptr(),
                strides.as_ptr(),
                format,
                ffi::AVCOL_RANGE_MPEG,
                frame.width,
                frame.height,
            )
        };
        if status < 0 {
            return Err(EngineError::Encoder("cannot initialise test image".into()));
        }
        frame.set_pts(0);
        let mut packets = Vec::new();
        let mut keep = |packet| {
            packets.push(packet);
            Ok(())
        };
        encoder.encode(Some(&frame), &mut keep)?;
        encoder.encode(None, &mut keep)?;
        if packets.is_empty() {
            return Err(EngineError::Encoder("no test packets".into()));
        }
        let parameters = encoder.codec_parameters();
        drop(encoder);
        let mut decoder = decode::decoder(&parameters, time_base)?;
        for packet in packets.iter().map(Some).chain([None]) {
            for decoded in decode::frames(&mut decoder, packet)? {
                if decoded.width == size.width as i32
                    && decoded.height == size.height as i32
                    && let Some(result) = layout(decoded.format)
                {
                    return Ok(result);
                }
            }
        }
        Err(EngineError::Encoder("no matching decoded image".into()))
    }

    fn limits(&self, format: ffi::AVPixelFormat, output: Layout) -> FormatCapability {
        let works = |size| {
            self.sample(format, size)
                .is_ok_and(|actual| actual == output)
        };
        let width = axis_limit(|width| works(Size::new(width, SHORT_SIDE)));
        let height = axis_limit(|height| works(Size::new(SHORT_SIDE, height)));
        let full_frame = width.zip(height).is_some_and(|(w, h)| {
            let size = Size::new(w, h);
            enough_memory(size, output, self.device.is_some()) && works(size)
        });
        FormatCapability {
            chroma: output.chroma.into(),
            depth: output.depth,
            width,
            height,
            full_frame,
        }
    }
}

// Leave headroom for the game. Account for multiple encoder/decoder surfaces
// and larger software reference pools. This budget never defines a reported limit.
fn enough_memory(size: Size, output: Layout, hardware: bool) -> bool {
    let pixels = u64::from(size.width) * u64::from(size.height);
    let bytes_per_pixel =
        if output.depth > 8 { 2 } else { 1 } * if output.chroma == "4:2:0" { 2 } else { 3 };
    let estimate = pixels * bytes_per_pixel * if hardware { 16 } else { 64 };
    crate::paths::physical_memory()
        .is_some_and(|(_, free)| estimate <= (free / 4).min(3 * 1024 * 1024 * 1024))
}

// A thin frame bounds memory use even on a driver accepting very large dimensions.
// Never report our resource guard as the encoder's maximum.
const SHORT_SIDE: u32 = 256;
const GUARD: u32 = 32768;

fn axis_limit(mut works: impl FnMut(u32) -> bool) -> Option<u32> {
    let mut low = 0;
    let mut high = 4096;
    while works(high) {
        if high == GUARD {
            return None;
        }
        low = high;
        high *= 2;
    }
    if low == 0 {
        if !works(SHORT_SIDE) {
            return None;
        }
        low = SHORT_SIDE;
    }
    // Search block-aligned sizes first. A refusal at an unaligned size
    // doesn't rule out a larger multiple of the codec's block size.
    if low + 16 < high && !works(low + 16) {
        high = low + 16;
    }
    while high - low > 16 {
        let middle = ((low + high) / 32) * 16;
        if works(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    for offset in [8, 4, 2] {
        if works(low + offset) {
            low += offset;
        }
    }
    Some(low)
}

pub fn probe_formats(target: &EncoderTarget) -> Result<Vec<FormatCapability>> {
    route_ffmpeg_logs();
    let codec = CString::new(target.name.as_str())
        .ok()
        .and_then(|name| AVCodec::find_encoder_by_name(&name))
        .filter(|codec| video_codec(codec) == Some(target.codec))
        .filter(|codec| match target.adapter {
            Some(_) => accepts_d3d11_frames(codec),
            None => is_software_encoder(&target.name),
        })
        .ok_or(EngineError::CodecUnavailable(target.codec))?;
    let probe = Probe {
        name: &target.name,
        device: target
            .adapter
            .map(|id| capture_device(EncoderChoice::Device(id)))
            .transpose()?,
    };
    let context = AVCodecContext::new(&codec);
    let mut inputs = context
        .get_supported_pix_fmts(Some(&codec))
        .map_err(ffmpeg_error)?
        .to_vec();
    let preferred = system_pixel_format(&target.name);
    inputs.retain(|&input| layout(input).is_some());
    if inputs.is_empty() {
        inputs.push(preferred);
    }
    inputs.sort_by_key(|&input| input != preferred);
    let mut rows = Vec::<FormatCapability>::new();
    for input in inputs {
        // Align both axes to 64 so that padded AV1 output cannot hide a valid format.
        let Ok(output) = probe.sample(input, Size::new(640, 384)) else {
            continue;
        };
        if !rows
            .iter()
            .any(|row| row.chroma == output.chroma && row.depth == output.depth)
        {
            rows.push(probe.limits(input, output));
        }
    }
    rows.sort_by(|a, b| (&a.chroma, a.depth).cmp(&(&b.chroma, b.depth)));
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_queries_search_each_axis_and_keep_unknown_limits_unknown() {
        for max in [1920, 2160, 4096, 5460, 7680, 8192] {
            assert_eq!(axis_limit(|n| n <= max), Some(max));
        }
        assert_eq!(axis_limit(|n| n <= 6144 && n % 16 == 0), Some(6144));
        assert_eq!(axis_limit(|_| true), None);
        assert_eq!(axis_limit(|_| false), None);
    }

    #[test]
    #[ignore = "requires working Windows video encoders"]
    fn probe_each_available_encoder() {
        let encoders = super::super::capture_encoders().expect("devices");
        let targets: Vec<_> = encoders
            .iter()
            .filter_map(EncoderTarget::for_encoder)
            .collect();
        assert!(!targets.is_empty());
        let mut missing = Vec::new();
        for target in targets {
            let formats = probe_formats(&target).expect("probe");
            eprintln!("{} {formats:?}", target.name);
            if formats.is_empty() {
                missing.push(target.name);
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
    }
}

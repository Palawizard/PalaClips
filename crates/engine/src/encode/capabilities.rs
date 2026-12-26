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

impl FormatCapability {
    fn unmeasured(output: Layout) -> Self {
        Self {
            chroma: output.chroma.into(),
            depth: output.depth,
            width: None,
            height: None,
            full_frame: false,
        }
    }

    // A format is told once when it works, then again with its limits.
    pub fn keep_in(self, rows: &mut Vec<Self>) {
        rows.retain(|row| (&row.chroma, row.depth) != (&self.chroma, self.depth));
        rows.push(self);
        rows.sort_by(|a, b| (&a.chroma, a.depth).cmp(&(&b.chroma, b.depth)));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    Format(FormatCapability),
    // Why a format is not in the list, or has no limits.
    Refused(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    chroma: &'static str,
    depth: i32,
}

impl std::fmt::Display for Layout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} in {} bits", self.chroma, self.depth)
    }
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
}

fn limits(
    output: Layout,
    sample: impl Fn(Size) -> Result<Layout>,
    roomy: impl Fn(Size) -> bool,
) -> Result<FormatCapability> {
    let works = |size| sample(size).is_ok_and(|actual| actual == output);
    let width = axis_limit(|width| works(Size::new(width, SHORT_SIDE)));
    let height = axis_limit(|height| works(Size::new(SHORT_SIDE, height)));
    let full_frame = width.zip(height).is_some_and(|(width, height)| {
        let size = Size::new(width, height);
        roomy(size) && works(size)
    });
    // A driver that stopped answering refuses every size: its limits would be false.
    sample(REFERENCE)?;
    Ok(FormatCapability {
        width,
        height,
        full_frame,
        ..FormatCapability::unmeasured(output)
    })
}

// Several surfaces per encoder and decoder, more on the processor, and room left for the game.
fn enough_memory(size: Size, output: Layout, hardware: bool, free: u64) -> bool {
    let pixels = u64::from(size.width) * u64::from(size.height);
    let bytes_per_pixel =
        if output.depth > 8 { 2 } else { 1 } * if output.chroma == "4:2:0" { 2 } else { 3 };
    let estimate = pixels * bytes_per_pixel * if hardware { 16 } else { 64 };
    estimate <= (free / 4).min(MOST_MEMORY)
}

const MOST_MEMORY: u64 = 3 * 1024 * 1024 * 1024;
// Both sides are multiples of 64: AV1 pads the others, and the decoded size would differ.
const REFERENCE: Size = Size::new(640, 384);
// A thin image keeps the memory low, and the guard is never told as a limit of the encoder.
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
    // Multiples of the block first: an unaligned size can be refused below the real limit.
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
    // A game may have taken the memory for a moment: a size refused only once is not a limit.
    (!works(high)).then_some(low)
}

pub fn probe_formats(target: &EncoderTarget, found: impl FnMut(Finding)) -> Result<()> {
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
    let roomy = |size, output| {
        let free = crate::paths::physical_memory().map(|(_, free)| free);
        free.is_some_and(|free| enough_memory(size, output, probe.device.is_some(), free))
    };
    search(
        &inputs,
        |input, size| probe.sample(input, size),
        roomy,
        found,
    )
}

fn search(
    inputs: &[ffi::AVPixelFormat],
    sample: impl Fn(ffi::AVPixelFormat, Size) -> Result<Layout>,
    roomy: impl Fn(Size, Layout) -> bool,
    mut found: impl FnMut(Finding),
) -> Result<()> {
    let mut known = Vec::new();
    let mut working = None;
    for &input in inputs {
        let refused = match sample(input, REFERENCE) {
            Ok(output) if known.contains(&output) => continue,
            Ok(output) => {
                known.push(output);
                working = Some(input);
                // Told before its limits: a driver can bring the process down while they are searched.
                found(Finding::Format(FormatCapability::unmeasured(output)));
                match limits(
                    output,
                    |size| sample(input, size),
                    |size| roomy(size, output),
                ) {
                    Ok(measured) => {
                        found(Finding::Format(measured));
                        continue;
                    }
                    Err(error) => format!("limits of {output}: {error}"),
                }
            }
            Err(error) => {
                let asked = layout(input).map(|asked| asked.to_string());
                format!("{}: {error}", asked.unwrap_or_default())
            }
        };
        found(Finding::Refused(refused));
        // A driver that stopped answering refuses what worked too: the list would look complete.
        if let Some(working) = working {
            sample(working, REFERENCE)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_queries_search_each_axis_and_keep_unknown_limits_unknown() {
        for max in (SHORT_SIDE..GUARD).step_by(2) {
            assert_eq!(axis_limit(|n| n <= max), Some(max));
        }
        assert_eq!(axis_limit(|n| n <= 6144 && n % 16 == 0), Some(6144));
        assert_eq!(axis_limit(|_| true), None);
        assert_eq!(axis_limit(|_| false), None);
    }

    #[test]
    fn a_driver_that_stops_answering_ends_the_search_and_a_refused_format_does_not() {
        let inputs = [
            ffi::AV_PIX_FMT_YUV420P,
            ffi::AV_PIX_FMT_YUV422P,
            ffi::AV_PIX_FMT_YUV444P,
        ];
        let search = |answers: &dyn Fn(ffi::AVPixelFormat) -> bool| {
            let mut told = Vec::new();
            let sample = |input, _| match layout(input).filter(|_| answers(input)) {
                Some(output) => Ok(output),
                None => Err(EngineError::Encoder("refused".into())),
            };
            let ended = super::search(
                &inputs,
                sample,
                |_, _| false,
                |finding| {
                    if let Finding::Format(row) = finding {
                        row.keep_in(&mut told);
                    }
                },
            );
            let told: Vec<_> = told.into_iter().map(|row| row.chroma).collect();
            (told, ended.is_ok())
        };
        let without_422 = search(&|input| input != ffi::AV_PIX_FMT_YUV422P);
        assert_eq!(without_422, (vec!["4:2:0".into(), "4:4:4".into()], true));
        let lost = std::cell::Cell::new(false);
        let stops = search(&|input| {
            lost.set(lost.get() || input == ffi::AV_PIX_FMT_YUV422P);
            !lost.get()
        });
        assert_eq!(stops, (vec!["4:2:0".into()], false));
        assert_eq!(search(&|_| false), (vec![], true));
    }

    #[test]
    fn a_size_refused_for_a_moment_is_not_told_as_a_limit() {
        for passing in [4096, 6144, 8192] {
            let mut asked = 0;
            let limit = axis_limit(|n| {
                asked += u32::from(n == passing);
                n <= 8192 && (n != passing || asked > 1)
            });
            assert!(
                limit.is_none() || limit == Some(8192),
                "{passing}: {limit:?}"
            );
        }
    }

    #[test]
    fn an_encoder_that_stops_answering_has_no_limits() {
        let output = Layout {
            chroma: "4:2:0",
            depth: 8,
        };
        let left = std::cell::Cell::new(usize::MAX);
        let sample = |size: Size| {
            left.set(left.get().saturating_sub(1));
            if left.get() > 0 && size.width.max(size.height) <= 4096 {
                Ok(output)
            } else {
                Err(EngineError::Encoder("device removed".into()))
            }
        };
        let measured = limits(output, sample, |_| true).expect("limits");
        assert_eq!((measured.width, measured.height), (Some(4096), Some(4096)));
        assert!(measured.full_frame);
        let measured = limits(output, sample, |_| false).expect("limits");
        assert!(!measured.full_frame);
        left.set(10);
        assert!(limits(output, sample, |_| true).is_err());
    }

    #[test]
    fn the_format_of_a_video_is_read_from_its_decoded_image() {
        let probe = Probe {
            name: "libsvtav1",
            device: None,
        };
        for (input, depth) in [
            (ffi::AV_PIX_FMT_YUV420P, 8),
            (ffi::AV_PIX_FMT_YUV420P10LE, 10),
        ] {
            let read = probe.sample(input, REFERENCE).expect("sample");
            assert_eq!(
                read,
                Layout {
                    chroma: "4:2:0",
                    depth
                }
            );
        }
    }

    #[test]
    fn a_format_told_again_with_its_limits_replaces_its_first_line() {
        let row = |chroma: &str, depth, width| FormatCapability {
            chroma: chroma.into(),
            depth,
            width,
            height: width,
            full_frame: width.is_some(),
        };
        let mut rows = Vec::new();
        for told in [
            row("4:4:4", 8, None),
            row("4:2:0", 10, None),
            row("4:2:0", 8, None),
            row("4:2:0", 8, Some(4096)),
        ] {
            told.keep_in(&mut rows);
        }
        let expected = [
            row("4:2:0", 8, Some(4096)),
            row("4:2:0", 10, None),
            row("4:4:4", 8, None),
        ];
        assert_eq!(rows, expected);
    }

    #[test]
    fn a_whole_image_is_only_tried_with_memory_to_spare() {
        let output = |chroma, depth| Layout { chroma, depth };
        let normal = output("4:2:0", 8);
        let size = Size::new(4096, 4096);
        let needed = 4096 * 4096 * 2 * 16;
        assert!(enough_memory(size, normal, true, needed * 4));
        assert!(!enough_memory(size, normal, true, needed * 4 - 4));
        assert!(!enough_memory(size, normal, false, needed * 4));
        assert!(!enough_memory(size, output("4:4:4", 10), true, needed * 4));
        let huge = Size::new(8192, 8192);
        assert!(!enough_memory(huge, output("4:2:0", 10), true, u64::MAX));
    }

    #[test]
    fn the_chroma_and_the_depth_are_read_from_the_pixel_format() {
        for (format, chroma, depth) in [
            (ffi::AV_PIX_FMT_NV12, "4:2:0", 8),
            (ffi::AV_PIX_FMT_P010LE, "4:2:0", 10),
            (ffi::AV_PIX_FMT_YUV422P, "4:2:2", 8),
            (ffi::AV_PIX_FMT_YUV444P10LE, "4:4:4", 10),
        ] {
            assert_eq!(layout(format), Some(Layout { chroma, depth }));
        }
        for other in [
            ffi::AV_PIX_FMT_BGRA,
            ffi::AV_PIX_FMT_GRAY8,
            ffi::AV_PIX_FMT_D3D11,
        ] {
            assert_eq!(layout(other), None);
        }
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
            let mut formats = Vec::new();
            let told = probe_formats(&target, |found| match found {
                Finding::Format(row) => row.keep_in(&mut formats),
                Finding::Refused(reason) => eprintln!("{} {reason}", target.name),
            });
            told.expect("probe");
            eprintln!("{} {formats:?}", target.name);
            if formats.is_empty() {
                missing.push(target.name);
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
    }
}

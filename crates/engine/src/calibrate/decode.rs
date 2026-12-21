use std::path::Path;

use rsmpeg::avcodec::AVCodecContext;
use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;
use rsmpeg::swscale::SwsContext;

use super::{AudioSignal, ClipSignals};
use crate::decode::{decoder, ffmpeg_error, frames, open_input, seconds};
use crate::error::{EngineError, Result};

const LUMA_WIDTH: i32 = 64;
const LUMA_HEIGHT: i32 = 36;

enum Decoder {
    Video {
        context: AVCodecContext,
        time_base: f64,
        scaler: Option<SwsContext>,
    },
    Audio {
        context: AVCodecContext,
        time_base: f64,
        track: usize,
    },
    Skip,
}

pub fn read_signals(path: &Path) -> Result<ClipSignals> {
    let mut input = open_input(path)?;
    let mut signals = ClipSignals::default();
    let mut decoders = Vec::new();
    for stream in input.streams() {
        let parameters = stream.codecpar();
        let time_base = seconds(1, stream.time_base);
        let kind = parameters.codec_type;
        if kind != ffi::AVMEDIA_TYPE_VIDEO && kind != ffi::AVMEDIA_TYPE_AUDIO {
            decoders.push(Decoder::Skip);
            continue;
        }
        let context = decoder(&parameters, stream.time_base)?;
        decoders.push(if kind == ffi::AVMEDIA_TYPE_VIDEO {
            Decoder::Video {
                context,
                time_base,
                scaler: None,
            }
        } else {
            signals.tracks.push(AudioSignal::default());
            Decoder::Audio {
                context,
                time_base,
                track: signals.tracks.len() - 1,
            }
        });
    }
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        if let Some(decoder) = decoders.get_mut(packet.stream_index as usize) {
            feed(decoder, Some(&packet), &mut signals)?;
        }
    }
    for decoder in &mut decoders {
        feed(decoder, None, &mut signals)?;
    }
    Ok(signals)
}

fn feed(
    decoder: &mut Decoder,
    packet: Option<&rsmpeg::avcodec::AVPacket>,
    signals: &mut ClipSignals,
) -> Result<()> {
    match decoder {
        Decoder::Skip => {}
        Decoder::Video {
            context,
            time_base,
            scaler,
        } => {
            for frame in frames(context, packet)? {
                let at = frame.best_effort_timestamp as f64 * *time_base;
                signals.brightness.push((at, mean_luma(&frame, scaler)?));
            }
        }
        Decoder::Audio {
            context,
            time_base,
            track,
        } => {
            for frame in frames(context, packet)? {
                append_mono(&frame, *time_base, &mut signals.tracks[*track]);
            }
        }
    }
    Ok(())
}

fn mean_luma(frame: &AVFrame, scaler: &mut Option<SwsContext>) -> Result<f32> {
    if scaler.is_none() {
        *scaler = SwsContext::get_context(
            frame.width,
            frame.height,
            frame.format,
            LUMA_WIDTH,
            LUMA_HEIGHT,
            ffi::AV_PIX_FMT_GRAY8,
            ffi::SWS_AREA,
            None,
            None,
            None,
        );
    }
    let scaler = scaler
        .as_mut()
        .ok_or_else(|| EngineError::Read("mise à l'échelle de la mesure impossible".into()))?;
    let mut gray = AVFrame::new();
    gray.set_width(LUMA_WIDTH);
    gray.set_height(LUMA_HEIGHT);
    gray.set_format(ffi::AV_PIX_FMT_GRAY8);
    gray.alloc_buffer().map_err(ffmpeg_error)?;
    scaler
        .scale_frame(frame, 0, frame.height, &mut gray)
        .map_err(ffmpeg_error)?;
    let stride = gray.linesize[0] as usize;
    let mut total = 0u64;
    for row in 0..LUMA_HEIGHT as usize {
        // SAFETY: the GRAY8 frame holds LUMA_HEIGHT rows of `stride` bytes, LUMA_WIDTH of them used.
        let line = unsafe {
            std::slice::from_raw_parts(gray.data[0].add(row * stride), LUMA_WIDTH as usize)
        };
        total += line.iter().map(|value| u64::from(*value)).sum::<u64>();
    }
    Ok(total as f32 / (LUMA_WIDTH * LUMA_HEIGHT) as f32)
}

fn append_mono(frame: &AVFrame, time_base: f64, signal: &mut AudioSignal) {
    if signal.samples.is_empty() {
        signal.start_s = frame.best_effort_timestamp as f64 * time_base;
        signal.rate = frame.sample_rate.max(1) as u32;
    }
    let channels = frame.ch_layout.nb_channels.max(1) as usize;
    let count = frame.nb_samples.max(0) as usize;
    if frame.format != ffi::AV_SAMPLE_FMT_FLTP {
        return;
    }
    for index in 0..count {
        let mut sum = 0.0f32;
        for channel in 0..channels.min(frame.data.len()) {
            // SAFETY: a planar float frame stores `nb_samples` f32 values per channel plane.
            sum += unsafe { *frame.data[channel].cast::<f32>().add(index) };
        }
        signal.samples.push(sum / channels as f32);
    }
}

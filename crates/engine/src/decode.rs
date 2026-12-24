use std::ffi::{CStr, CString};
use std::path::Path;

use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters, AVPacket};
use rsmpeg::avformat::AVFormatContextInput;
use rsmpeg::avutil::{AVChannelLayout, AVFrame, AVRational};
use rsmpeg::error::RsmpegError;
use rsmpeg::ffi;
use rsmpeg::swresample::SwrContext;

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::encode::route_ffmpeg_logs;
use crate::error::{EngineError, Result};

const MOST_ERRORS_AT_ONCE: usize = 64;

pub(crate) fn open_input(path: &Path) -> Result<AVFormatContextInput> {
    route_ffmpeg_logs();
    let url = CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| EngineError::Read("chemin de fichier invalide".into()))?;
    AVFormatContextInput::open(&url).map_err(|error| EngineError::Read(error.to_string()))
}

pub(crate) fn ffmpeg_error(error: RsmpegError) -> EngineError {
    EngineError::Read(error.to_string())
}

pub(crate) fn seconds(ts: i64, base: AVRational) -> f64 {
    ts as f64 * f64::from(base.num) / f64::from(base.den.max(1))
}

pub(crate) fn timestamp(seconds: f64, base: AVRational) -> i64 {
    (seconds * f64::from(base.den) / f64::from(base.num.max(1))).round() as i64
}

pub(crate) fn decoder(
    parameters: &AVCodecParameters,
    time_base: AVRational,
) -> Result<AVCodecContext> {
    let mut context = unopened_decoder(parameters, time_base, None)?;
    context.open(None).map_err(ffmpeg_error)?;
    Ok(context)
}

pub(crate) fn unopened_decoder(
    parameters: &AVCodecParameters,
    time_base: AVRational,
    preferred: Option<&CStr>,
) -> Result<AVCodecContext> {
    let codec = preferred
        .and_then(AVCodec::find_decoder_by_name)
        .or_else(|| AVCodec::find_decoder(parameters.codec_id))
        .ok_or_else(|| EngineError::Read("décodeur absent".into()))?;
    let mut context = AVCodecContext::new(&codec);
    context.apply_codecpar(parameters).map_err(ffmpeg_error)?;
    // A PCM file may only count its channels, and the resampler refuses sound that names none.
    let channels = context.ch_layout.nb_channels;
    if channels > 0 && context.ch_layout.order == ffi::AV_CHANNEL_ORDER_UNSPEC {
        context.set_ch_layout(AVChannelLayout::from_nb_channels(channels).into_inner());
    }
    context.set_pkt_timebase(time_base);
    Ok(context)
}

pub(crate) fn frames(
    context: &mut AVCodecContext,
    packet: Option<&AVPacket>,
) -> Result<Vec<AVFrame>> {
    context.send_packet(packet).map_err(ffmpeg_error)?;
    let mut decoded = Vec::new();
    loop {
        match context.receive_frame() {
            Ok(frame) => decoded.push(frame),
            Err(RsmpegError::DecoderDrainError | RsmpegError::DecoderFlushedError) => {
                return Ok(decoded);
            }
            Err(error) => return Err(ffmpeg_error(error)),
        }
    }
}

#[derive(Default)]
pub(crate) struct Readable {
    pub(crate) frames: Vec<AVFrame>,
    pub(crate) error: Option<EngineError>,
}

pub(crate) fn readable_frames(context: &mut AVCodecContext, packet: Option<&AVPacket>) -> Readable {
    let mut readable = Readable {
        error: context.send_packet(packet).map_err(ffmpeg_error).err(),
        frames: Vec::new(),
    };
    let mut errors = 0;
    while errors < MOST_ERRORS_AT_ONCE {
        match context.receive_frame() {
            Ok(frame) => readable.frames.push(frame),
            Err(RsmpegError::DecoderDrainError | RsmpegError::DecoderFlushedError) => break,
            Err(error) => {
                errors += 1;
                readable.error.get_or_insert(ffmpeg_error(error));
            }
        }
    }
    readable
}

pub(crate) struct Resampler {
    context: SwrContext,
    from: (ffi::AVSampleFormat, i32, i32),
}

fn converted(
    frame: &AVFrame,
    channels: AVChannelLayout,
    format: ffi::AVSampleFormat,
    rate: i32,
    resampler: &mut Option<Resampler>,
) -> Result<AVFrame> {
    let from = (frame.format, frame.sample_rate, frame.ch_layout.nb_channels);
    if resampler.as_ref().is_none_or(|known| known.from != from) {
        let mut context = SwrContext::new(
            &channels,
            format,
            rate,
            &frame.ch_layout,
            frame.format,
            frame.sample_rate,
        )
        .map_err(ffmpeg_error)?;
        context.init().map_err(ffmpeg_error)?;
        *resampler = Some(Resampler { context, from });
    }
    let resampler = resampler
        .as_mut()
        .ok_or_else(|| EngineError::Read("rééchantillonnage impossible".into()))?;
    let mut output = AVFrame::new();
    output.set_ch_layout(channels.into_inner());
    output.set_format(format);
    output.set_sample_rate(rate);
    resampler
        .context
        .convert_frame(Some(frame), &mut output)
        .map_err(ffmpeg_error)?;
    Ok(output)
}

// The same channels at the same rate, one plane each.
pub(crate) fn planar(frame: &AVFrame, resampler: &mut Option<Resampler>) -> Result<AVFrame> {
    let channels = AVChannelLayout::clone(&frame.ch_layout());
    let planes = ffi::AV_SAMPLE_FMT_FLTP;
    converted(frame, channels, planes, frame.sample_rate, resampler)
}

pub(crate) fn interleaved(frame: &AVFrame, resampler: &mut Option<Resampler>) -> Result<Vec<f32>> {
    let stereo = AVChannelLayout::from_nb_channels(CHANNELS as i32);
    let packed = ffi::AV_SAMPLE_FMT_FLT;
    let output = converted(frame, stereo, packed, SAMPLE_RATE as i32, resampler)?;
    let count = output.nb_samples.max(0) as usize * CHANNELS;
    if count == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: swr_convert_frame filled `nb_samples` interleaved stereo f32 samples in data[0].
    Ok(unsafe { std::slice::from_raw_parts(output.data[0].cast::<f32>(), count) }.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mono(rate: i32) -> AVFrame {
        let mut frame = AVFrame::new();
        frame.set_ch_layout(AVChannelLayout::from_nb_channels(1).into_inner());
        frame.set_format(ffi::AV_SAMPLE_FMT_FLTP);
        frame.set_sample_rate(rate);
        frame.set_nb_samples(1_024);
        frame.alloc_buffer().expect("buffer");
        // SAFETY: the buffer was just allocated for 1024 mono samples.
        unsafe { std::slice::from_raw_parts_mut(frame.data[0].cast::<f32>(), 1_024) }.fill(0.5);
        frame
    }

    #[test]
    fn sound_that_changes_shape_on_the_way_keeps_its_length() {
        let mut resampler = None;
        for rate in [44_100, 24_000, 48_000] {
            let frames: usize = (0..20)
                .map(|_| interleaved(&mono(rate), &mut resampler).expect("convert"))
                .map(|samples| samples.len() / CHANNELS)
                .sum();
            let expected = 20 * 1_024 * SAMPLE_RATE as usize / rate as usize;
            assert!(frames.abs_diff(expected) < 100, "{rate}: {frames}");
        }
    }

    #[test]
    fn sound_that_changes_shape_on_the_way_still_becomes_planes() {
        let mut resampler = None;
        for (channels, rate) in [(1, 44_100), (2, 24_000), (1, 48_000)] {
            let packed = {
                let mut source = None;
                let layout = AVChannelLayout::from_nb_channels(channels);
                let format = ffi::AV_SAMPLE_FMT_S16;
                converted(&mono(rate), layout, format, rate, &mut source).expect("packed")
            };
            let planes = planar(&packed, &mut resampler).expect("planes");
            assert_eq!(planes.format, ffi::AV_SAMPLE_FMT_FLTP);
            assert_eq!(planes.sample_rate, rate);
            assert_eq!(planes.ch_layout.nb_channels, channels);
            assert_eq!(planes.nb_samples, 1_024);
        }
    }

    #[test]
    fn sound_of_another_shape_becomes_stereo_at_the_rate_of_the_app() {
        let mut resampler = None;
        let mut heard = Vec::new();
        for _ in 0..44 {
            heard.extend(interleaved(&mono(44_100), &mut resampler).expect("convert"));
        }
        let expected = 44 * 1_024 * SAMPLE_RATE as usize / 44_100;
        assert!((heard.len() / CHANNELS).abs_diff(expected) < 100);
        let middle = &heard[heard.len() / 4..heard.len() / 2];
        let level = middle[0];
        assert!((0.3..0.6).contains(&level), "{level}");
        assert!(middle.iter().all(|sample| (sample - level).abs() < 0.01));
    }
}

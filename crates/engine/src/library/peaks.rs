use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avformat::AVFormatContextInput;
use rsmpeg::avutil::{AVChannelLayout, AVFrame};
use rsmpeg::ffi;
use rsmpeg::swresample::SwrContext;

use super::streams::Streams;
use crate::decode::{decoder, ffmpeg_error, frames, open_input, seconds};
use crate::error::Result;

pub const PEAK_BINS: usize = 1_600;

// Nothing when the clip has no such track, or when the reading is cancelled.
pub fn clip_peaks(clip: &Path, track: usize, cancel: &AtomicBool) -> Result<Option<Vec<u8>>> {
    read_peaks(clip, track, || cancel.load(Ordering::Relaxed))
}

fn read_peaks(
    clip: &Path,
    track: usize,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<u8>>> {
    let mut input = open_input(clip)?;
    let Some(sound) = Streams::of(&input).sounds.into_iter().nth(track) else {
        return Ok(None);
    };
    keep_only(&mut input, sound.index);
    let mut decoder = decoder(&sound.parameters, sound.time_base)?;
    let mut peaks = Peaks::over(length_secs(&input, sound.index));
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        if cancelled() {
            return Ok(None);
        }
        if packet.stream_index as usize == sound.index {
            for frame in frames(&mut decoder, Some(&packet))? {
                peaks.raise(
                    &frame,
                    seconds(frame.best_effort_timestamp, sound.time_base),
                )?;
            }
        }
    }
    for frame in frames(&mut decoder, None)? {
        peaks.raise(
            &frame,
            seconds(frame.best_effort_timestamp, sound.time_base),
        )?;
    }
    Ok(Some(peaks.levels()))
}

// The images are most of the file: the reading jumps over them.
fn keep_only(input: &mut AVFormatContextInput, kept: usize) {
    for (index, stream) in input.streams_mut().iter_mut().enumerate() {
        if index != kept {
            stream.set_discard(ffi::AVDISCARD_ALL);
        }
    }
}

fn length_secs(input: &AVFormatContextInput, index: usize) -> f64 {
    let stream = &input.streams()[index];
    if stream.duration > 0 {
        seconds(stream.duration, stream.time_base)
    } else {
        input.duration.max(1) as f64 / f64::from(ffi::AV_TIME_BASE)
    }
}

struct Peaks {
    bins: Vec<f32>,
    length_secs: f64,
    converter: Option<SwrContext>,
}

impl Peaks {
    fn over(length_secs: f64) -> Self {
        Self {
            bins: vec![0.0; PEAK_BINS],
            length_secs,
            converter: None,
        }
    }

    fn raise(&mut self, frame: &AVFrame, start_secs: f64) -> Result<()> {
        if frame.format != ffi::AV_SAMPLE_FMT_FLTP {
            let converted = as_planes(frame, &mut self.converter)?;
            return self.raise(&converted, start_secs);
        }
        let rate = f64::from(frame.sample_rate.max(1));
        let samples = frame.nb_samples.max(0) as usize;
        for channel in 0..frame.ch_layout.nb_channels.max(0) as usize {
            // SAFETY: an FLTP frame holds `nb_samples` f32 values in each channel plane.
            let plane = unsafe {
                std::slice::from_raw_parts(
                    frame.extended_data.add(channel).read().cast::<f32>(),
                    samples,
                )
            };
            for (offset, value) in plane.iter().enumerate() {
                let at = start_secs + offset as f64 / rate;
                let bin = ((at / self.length_secs) * PEAK_BINS as f64) as usize;
                if let Some(peak) = self.bins.get_mut(bin.min(PEAK_BINS - 1)) {
                    *peak = peak.max(value.abs());
                }
            }
        }
        Ok(())
    }

    fn levels(self) -> Vec<u8> {
        let level = |peak: f32| (peak.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.bins.into_iter().map(level).collect()
    }
}

// The same channels at the same rate: PCM or FLAC draws the wave that AAC would.
fn as_planes(frame: &AVFrame, converter: &mut Option<SwrContext>) -> Result<AVFrame> {
    let (layout, rate) = (&frame.ch_layout, frame.sample_rate);
    let converter = match converter {
        Some(converter) => converter,
        none => {
            let planes = ffi::AV_SAMPLE_FMT_FLTP;
            let mut context = SwrContext::new(layout, planes, rate, layout, frame.format, rate)
                .map_err(ffmpeg_error)?;
            context.init().map_err(ffmpeg_error)?;
            none.insert(context)
        }
    };
    let mut converted = AVFrame::new();
    converted.set_ch_layout(AVChannelLayout::clone(&frame.ch_layout()).into_inner());
    converted.set_format(ffi::AV_SAMPLE_FMT_FLTP);
    converted.set_sample_rate(rate);
    converter
        .convert_frame(Some(frame), &mut converted)
        .map_err(ffmpeg_error)?;
    Ok(converted)
}

#[cfg(test)]
mod tests;

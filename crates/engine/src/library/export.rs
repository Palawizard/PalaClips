use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avcodec::{AVCodecContext, AVPacket};
use rsmpeg::avutil::{AVFrame, AVRational, ra};
use rsmpeg::ffi;
use rsmpeg::swscale::SwsContext;
use serde::Deserialize;

use super::SAME_IMAGE_SECS;
use super::ensure_free_space;
use super::losses::Losses;
use super::sounds::{MixedTrack, Part, Sounds};
use super::streams::{Stream, Streams, UNKNOWN_FPS};
use crate::audio::bounded_gain;
use crate::decode::{decoder, ffmpeg_error, frames, open_input, seconds, timestamp};
use crate::encode::{EncoderInfo, Size, SystemFrameEncoder, codec_of_id, pick_encoder_for_file};
use crate::error::{EngineError, Result};
use crate::mux::Mp4Writer;
use crate::packets::{Packets, late_by, noticed, shift_back, shown_at};

pub const MIN_EXPORT_SECS: f64 = 0.5;
const UNKNOWN_KBPS: u32 = 20_000;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ExportRequest {
    pub source: PathBuf,
    pub output: PathBuf,
    pub start_secs: f64,
    pub end_secs: f64,
    pub precise: bool,
    pub tracks: Vec<usize>,
    #[serde(default)]
    pub gains: Vec<f32>,
    pub mix: bool,
    pub mix_title: String,
    pub mix_kbps: u32,
}

pub fn partial_path(output: &Path) -> PathBuf {
    output.with_extension("part.mp4")
}

// `reserved` tells the names that files about to be written already have.
pub fn free_path(wanted: &Path, reserved: impl Fn(&Path) -> bool) -> PathBuf {
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy();
    let others = (2..).map(|index| wanted.with_file_name(format!("{stem}_{index}.mp4")));
    let taken = |path: &Path| path.exists() || partial_path(path).exists() || reserved(path);
    std::iter::once(wanted.to_path_buf())
        .chain(others)
        .find(|path| !taken(path))
        .unwrap_or_else(|| wanted.to_path_buf())
}

pub(super) fn publish(partial: &Path, output: &Path) -> Result<()> {
    let renamed = std::fs::rename(partial, output);
    if renamed.is_err()
        && let Err(error) = std::fs::remove_file(partial)
    {
        tracing::warn!(%error, partial = %partial.display(), "partial file not removed");
    }
    Ok(renamed?)
}

pub fn export_clip(
    request: &ExportRequest,
    encoders: &[EncoderInfo],
    progress: &mut dyn FnMut(f64),
    cancel: &AtomicBool,
) -> Result<Losses> {
    let partial = partial_path(&request.output);
    if let Some(dir) = partial.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match Export::open(request, encoders, &partial).and_then(|export| export.run(progress, cancel))
    {
        Ok(losses) => {
            publish(&partial, &request.output)?;
            losses.log(&request.source);
            Ok(losses)
        }
        Err(error) => {
            std::fs::remove_file(&partial).ok();
            Err(error)
        }
    }
}

// Unlike a cut, a copy of the whole file keeps the sound that comes before its first image.
pub(super) fn copy_whole(
    request: &ExportRequest,
    partial: &Path,
    progress: &mut dyn FnMut(f64),
    cancel: &AtomicBool,
) -> Result<Losses> {
    let mut copy = Export::open(request, &[], partial)?;
    copy.begin = Some(0.0);
    copy.run(progress, cancel)
}

struct PreciseVideo {
    decoder: AVCodecContext,
    encoder: SystemFrameEncoder,
    scaler: Option<SwsContext>,
    size: Size,
}

impl PreciseVideo {
    fn open(source: &Path, streams: &Streams, encoders: &[EncoderInfo]) -> Result<Self> {
        let video = streams.video()?;
        let parameters = &video.parameters;
        let codec = codec_of_id(parameters.codec_id).ok_or_else(|| {
            EngineError::Encoder("the video codec of this clip can not be encoded again".into())
        })?;
        let encoder = pick_encoder_for_file(encoders, codec)?;
        let size = Size::new(parameters.width as u32, parameters.height as u32);
        Ok(Self {
            decoder: decoder(parameters, video.time_base)?,
            encoder: SystemFrameEncoder::open(
                &encoder.name,
                size,
                video.time_base,
                video.rate.unwrap_or(ra(UNKNOWN_FPS as i32, 1)),
                kbps_of(source, streams, video),
            )?,
            scaler: None,
            size,
        })
    }
}

fn kbps_of(source: &Path, streams: &Streams, video: &Stream) -> u32 {
    let own = (video.parameters.bit_rate / 1_000) as u32;
    let whole_file = || {
        let bits = std::fs::metadata(source).ok()?.len() as f64 * 8.0;
        (streams.duration_secs > 0.0).then(|| (bits / streams.duration_secs / 1_000.0) as u32)
    };
    let known = (own > 0).then_some(own).or_else(whole_file);
    known.unwrap_or(UNKNOWN_KBPS).clamp(2_000, 200_000)
}

struct Export<'a> {
    request: &'a ExportRequest,
    packets: Packets,
    writer: Mp4Writer,
    video: usize,
    video_base: AVRational,
    precise: Option<PreciseVideo>,
    sounds: Sounds,
    begin: Option<f64>,
    late_start: Option<f64>,
    last_image: Option<f64>,
}

impl<'a> Export<'a> {
    fn open(request: &'a ExportRequest, encoders: &[EncoderInfo], partial: &Path) -> Result<Self> {
        if request.end_secs - request.start_secs.max(0.0) < MIN_EXPORT_SECS {
            return Err(EngineError::ExportTooShort);
        }
        let input = open_input(&request.source)?;
        let streams = Streams::of(&input);
        let video = streams.video()?;
        if let Some(dir) = partial.parent() {
            ensure_free_space(dir, request.size_bytes(streams.duration_secs)?)?;
        }
        let precise = if request.precise {
            Some(PreciseVideo::open(&request.source, &streams, encoders)?)
        } else {
            None
        };
        let mut image = video.copied();
        image.title = None;
        if let Some(precise) = &precise {
            image.codec_parameters = precise.encoder.codec_parameters();
        }
        let sounds = request.sounds(&streams.sounds)?;
        let written = [&[image], sounds.written()].concat();
        let mut packets = Packets::new(input, video.index, video.time_base);
        let first_image = packets.seek_before(request.start_secs)?;
        let begin = if precise.is_some() {
            Some(request.start_secs.max(0.0))
        } else {
            first_image
        };
        Ok(Self {
            writer: Mp4Writer::create(partial, &written)?,
            video: video.index,
            video_base: video.time_base,
            request,
            packets,
            precise,
            sounds,
            begin,
            late_start: late_by(first_image, request.start_secs),
            last_image: None,
        })
    }

    fn run(mut self, progress: &mut dyn FnMut(f64), cancel: &AtomicBool) -> Result<Losses> {
        let start = self.request.start_secs.max(0.0);
        let end = self.request.end_secs;
        let mut cut = self.begin;
        let mut video_done = false;
        while let Some(packet) = self.packets.read()? {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::ExportCancelled);
            }
            if packet.stream_index as usize == self.video {
                if video_done {
                    continue;
                }
                let at = seconds(shown_at(&packet), self.video_base);
                let begin = *cut.get_or_insert(at);
                progress(((at - begin) / (end - begin)).clamp(0.0, 1.0));
                video_done = self.video_packet(packet, Part { begin, end }, start)?;
            } else if let Some(begin) = cut {
                self.sounds
                    .packet(packet, Part { begin, end }, &mut self.writer)?;
            }
            if video_done && self.sounds.are_done() {
                break;
            }
        }
        if self.precise.is_some() && !video_done {
            self.encode_images(None, start, end)?;
        }
        let losses = self.finish(cut.unwrap_or(start))?;
        progress(1.0);
        Ok(losses)
    }

    fn finish(mut self, begin: f64) -> Result<Losses> {
        if let Some(video) = self.precise.as_mut() {
            let writer = &mut self.writer;
            video
                .encoder
                .encode(None, &mut |packet| writer.write(0, packet))?;
        }
        self.sounds.finish(begin, &mut self.writer)?;
        let last_image = self.last_image.ok_or(EngineError::ExportEmpty)?;
        self.writer.finish()?;
        Ok(Losses {
            late_start_secs: self.late_start,
            missing_secs: noticed(self.request.end_secs - last_image),
            late_tracks: self.sounds.late(&self.request.source, begin),
        })
    }

    fn video_packet(&mut self, mut packet: AVPacket, part: Part, start: f64) -> Result<bool> {
        if self.precise.is_some() {
            return self.encode_images(Some(&packet), start, part.end);
        }
        let base = self.video_base;
        if seconds(packet.dts, base) >= part.end {
            return Ok(true);
        }
        let shown = seconds(shown_at(&packet), base);
        if shown >= start {
            self.last_image = Some(self.last_image.map_or(shown, |last| last.max(shown)));
        }
        shift_back(&mut packet, timestamp(part.begin, base));
        self.writer.write(0, packet)?;
        Ok(false)
    }

    fn encode_images(&mut self, packet: Option<&AVPacket>, start: f64, end: f64) -> Result<bool> {
        let base = self.video_base;
        let Some(video) = self.precise.as_mut() else {
            return Ok(false);
        };
        let mut finished = false;
        for frame in frames(&mut video.decoder, packet)? {
            let at = seconds(frame.best_effort_timestamp, base);
            if at < start - SAME_IMAGE_SECS {
                continue;
            }
            if at >= end - SAME_IMAGE_SECS {
                finished = true;
                continue;
            }
            let mut converted = to_encoder_format(&frame, video)?;
            converted.set_pts(timestamp((at - start).max(0.0), base));
            let writer = &mut self.writer;
            video
                .encoder
                .encode(Some(&converted), &mut |packet| writer.write(0, packet))?;
            self.last_image = Some(at);
        }
        Ok(finished)
    }
}

impl ExportRequest {
    // A new encoding aims at the bitrate of the source: both ways write about its share of the file.
    fn size_bytes(&self, duration_secs: f64) -> Result<u64> {
        let whole = std::fs::metadata(&self.source)?.len();
        let asked = self.end_secs.min(duration_secs) - self.start_secs.max(0.0);
        let share = (asked / duration_secs).clamp(0.0, 1.0);
        Ok((whole as f64 * share) as u64)
    }

    fn sounds(&self, sounds: &[Stream]) -> Result<Sounds> {
        if !self.mix || self.tracks.is_empty() {
            return Sounds::copied(sounds, &self.tracks);
        }
        let gain = |place| bounded_gain(self.gains.get(place).copied(), 1.0);
        let inputs = self.tracks.iter().enumerate();
        let mixed = MixedTrack {
            title: Some(self.mix_title.clone()),
            inputs: inputs.map(|(place, track)| (*track, gain(place))).collect(),
        };
        Sounds::mixed(sounds, vec![mixed], self.mix_kbps)
    }
}

fn to_encoder_format(frame: &AVFrame, video: &mut PreciseVideo) -> Result<AVFrame> {
    let (width, height) = (video.size.width as i32, video.size.height as i32);
    let format = video.encoder.pixel_format();
    if video.scaler.is_none() {
        video.scaler = SwsContext::get_context(
            frame.width,
            frame.height,
            frame.format,
            width,
            height,
            format,
            ffi::SWS_BILINEAR,
            None,
            None,
            None,
        );
    }
    let scaler = video
        .scaler
        .as_mut()
        .ok_or_else(|| EngineError::Encoder("image conversion failed".into()))?;
    let mut converted = AVFrame::new();
    converted.set_width(width);
    converted.set_height(height);
    converted.set_format(format);
    converted.alloc_buffer().map_err(ffmpeg_error)?;
    scaler
        .scale_frame(frame, 0, frame.height, &mut converted)
        .map_err(ffmpeg_error)?;
    Ok(converted)
}

#[cfg(test)]
mod encoder_tests;
#[cfg(test)]
mod file_tests;

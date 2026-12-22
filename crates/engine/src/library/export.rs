use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avcodec::{AVCodecContext, AVCodecParameters, AVPacket};
use rsmpeg::avutil::{AVFrame, AVRational};
use rsmpeg::ffi;
use rsmpeg::swscale::SwsContext;
use serde::Deserialize;

use super::mixer::Mixer;
use super::stream_title;
use crate::audio::{CHANNELS, SAMPLE_RATE, bounded_gain};
use crate::config::EncoderChoice;
use crate::decode::{
    Resampler, decoder, ffmpeg_error, frames, interleaved, open_input, seconds, timestamp,
};
use crate::encode::{AacEncoder, EncoderInfo, Size, SystemFrameEncoder, codec_of_id, pick_encoder};
use crate::error::{EngineError, Result};
use crate::mux::{Mp4Writer, MuxStream};
use crate::packets::{Packets, late_by};

const AUDIO_LEAD_SECS: f64 = 0.03;
pub const MIN_EXPORT_SECS: f64 = 0.5;
const SHORTER_BY_SECS: f64 = 0.5;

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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exported {
    pub late_start_secs: Option<f64>,
    pub missing_secs: Option<f64>,
    pub late_tracks: Vec<usize>,
}

pub fn partial_path(output: &Path) -> PathBuf {
    output.with_extension("part.mp4")
}

pub(super) fn publish(partial: &Path, output: &Path) -> Result<()> {
    let renamed = std::fs::rename(partial, output);
    if renamed.is_err()
        && let Err(error) = std::fs::remove_file(partial)
    {
        tracing::warn!(%error, partial = %partial.display(), "fichier partiel non retiré");
    }
    Ok(renamed?)
}

pub fn export_clip(
    request: &ExportRequest,
    encoders: &[EncoderInfo],
    progress: &mut dyn FnMut(f64),
    cancel: &AtomicBool,
) -> Result<Exported> {
    let partial = partial_path(&request.output);
    if let Some(dir) = partial.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match Export::open(request, encoders, &partial).and_then(|export| export.run(progress, cancel))
    {
        Ok(exported) => {
            publish(&partial, &request.output)?;
            Ok(exported)
        }
        Err(error) => {
            std::fs::remove_file(&partial).ok();
            Err(error)
        }
    }
}

struct AudioIn {
    stream: usize,
    time_base: AVRational,
    decoder: Option<(AVCodecContext, Option<Resampler>)>,
    done: bool,
}

struct PreciseVideo {
    decoder: AVCodecContext,
    encoder: SystemFrameEncoder,
    scaler: Option<SwsContext>,
    size: Size,
}

struct Export<'a> {
    request: &'a ExportRequest,
    packets: Packets,
    writer: Mp4Writer,
    video: usize,
    video_base: AVRational,
    precise: Option<PreciseVideo>,
    audio: Vec<AudioIn>,
    mix: Option<(Mixer, AacEncoder)>,
    begin: Option<f64>,
    late_start: Option<f64>,
    last_image: Option<f64>,
}

impl<'a> Export<'a> {
    #[expect(clippy::too_many_lines)]
    fn open(request: &'a ExportRequest, encoders: &[EncoderInfo], partial: &Path) -> Result<Self> {
        if request.end_secs - request.start_secs.max(0.0) < MIN_EXPORT_SECS {
            return Err(EngineError::ExportTooShort);
        }
        let input = open_input(&request.source)?;
        let streams: Vec<(AVCodecParameters, AVRational, AVRational, Option<String>)> = input
            .streams()
            .iter()
            .map(|stream| {
                (
                    stream.codecpar().clone(),
                    stream.time_base,
                    stream.avg_frame_rate,
                    stream_title(stream),
                )
            })
            .collect();
        let video = streams
            .iter()
            .position(|(parameters, ..)| parameters.codec_type == ffi::AVMEDIA_TYPE_VIDEO)
            .ok_or(EngineError::NotAVideo)?;
        let audio_streams: Vec<usize> = streams
            .iter()
            .enumerate()
            .filter(|(_, (parameters, ..))| parameters.codec_type == ffi::AVMEDIA_TYPE_AUDIO)
            .map(|(index, _)| index)
            .collect();
        let selected = request
            .tracks
            .iter()
            .map(|position| {
                audio_streams
                    .get(*position)
                    .copied()
                    .ok_or(EngineError::NoStream)
            })
            .collect::<Result<Vec<_>>>()?;
        let (video_parameters, video_base, frame_rate, _) = &streams[video];
        let precise = if request.precise {
            let codec = codec_of_id(video_parameters.codec_id).ok_or_else(|| {
                EngineError::Encoder("codec vidéo de ce clip non réencodable".into())
            })?;
            let encoder = pick_encoder(encoders, codec, EncoderChoice::Auto)
                .or_else(|_| pick_encoder(encoders, codec, EncoderChoice::Cpu))?;
            let size = Size::new(
                video_parameters.width as u32,
                video_parameters.height as u32,
            );
            let duration = input.duration.max(1) as f64 / f64::from(ffi::AV_TIME_BASE);
            let file_kbps = std::fs::metadata(&request.source)
                .map(|meta| (meta.len() as f64 * 8.0 / duration / 1_000.0) as u32)
                .unwrap_or(20_000);
            let source_kbps = (video_parameters.bit_rate / 1_000) as u32;
            let bitrate = if source_kbps > 0 {
                source_kbps
            } else {
                file_kbps
            }
            .clamp(2_000, 200_000);
            Some(PreciseVideo {
                decoder: decoder(video_parameters, *video_base)?,
                encoder: SystemFrameEncoder::open(
                    &encoder.name,
                    size,
                    *video_base,
                    *frame_rate,
                    bitrate,
                )?,
                scaler: None,
                size,
            })
        } else {
            None
        };
        let mut specs = vec![MuxStream {
            codec_parameters: precise.as_ref().map_or_else(
                || video_parameters.clone(),
                |video| video.encoder.codec_parameters(),
            ),
            time_base: *video_base,
            frame_rate: (frame_rate.num > 0 && frame_rate.den > 0)
                .then(|| (frame_rate.num / frame_rate.den) as u32),
            title: None,
        }];
        let mix = if request.mix && !selected.is_empty() {
            let encoder = AacEncoder::open(SAMPLE_RATE, CHANNELS, request.mix_kbps)?;
            specs.push(MuxStream {
                codec_parameters: encoder.codec_parameters(),
                time_base: encoder.time_base(),
                frame_rate: None,
                title: Some(request.mix_title.clone()),
            });
            Some((Mixer::new(selected.len()), encoder))
        } else {
            for stream in &selected {
                let (parameters, base, _, title) = &streams[*stream];
                specs.push(MuxStream {
                    codec_parameters: parameters.clone(),
                    time_base: *base,
                    frame_rate: None,
                    title: title.clone(),
                });
            }
            None
        };
        let audio = selected
            .iter()
            .map(|stream| {
                let (parameters, base, ..) = &streams[*stream];
                Ok(AudioIn {
                    stream: *stream,
                    time_base: *base,
                    decoder: if mix.is_some() {
                        Some((decoder(parameters, *base)?, None))
                    } else {
                        None
                    },
                    done: false,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut packets = Packets::new(input, video, *video_base);
        let first_image = packets.seek_before(request.start_secs)?;
        let begin = if precise.is_some() {
            Some(request.start_secs.max(0.0))
        } else {
            first_image
        };
        Ok(Self {
            writer: Mp4Writer::create(partial, &specs)?,
            video_base: *video_base,
            request,
            packets,
            video,
            precise,
            audio,
            mix,
            begin,
            late_start: late_by(first_image, request.start_secs),
            last_image: None,
        })
    }

    fn run(mut self, progress: &mut dyn FnMut(f64), cancel: &AtomicBool) -> Result<Exported> {
        let start = self.request.start_secs.max(0.0);
        let end = self.request.end_secs;
        let mut cut = self.begin;
        let mut video_done = false;
        while let Some(mut packet) = self.packets.read()? {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::ExportCancelled);
            }
            let stream = packet.stream_index as usize;
            if stream == self.video {
                if video_done {
                    continue;
                }
                let at = seconds(
                    if packet.pts == ffi::AV_NOPTS_VALUE {
                        packet.dts
                    } else {
                        packet.pts
                    },
                    self.video_base,
                );
                let begin = *cut.get_or_insert(at);
                progress(((at - begin) / (end - begin)).clamp(0.0, 1.0));
                video_done = self.video_packet(packet, begin, start, end)?;
            } else if let Some(position) =
                self.audio.iter().position(|audio| audio.stream == stream)
            {
                let Some(begin) = cut else { continue };
                let base = self.audio[position].time_base;
                let at = seconds(packet.pts, base);
                if at >= end {
                    self.audio[position].done = true;
                    continue;
                }
                if at + AUDIO_LEAD_SECS < begin || self.audio[position].done {
                    continue;
                }
                if self.mix.is_some() {
                    self.mix_packet(position, Some(&packet), begin)?;
                } else {
                    let shift = timestamp(begin, base);
                    packet.set_pts(packet.pts - shift);
                    packet.set_dts(packet.dts - shift);
                    self.writer.write(position + 1, packet)?;
                }
            }
            if video_done && self.audio.iter().all(|audio| audio.done) {
                break;
            }
        }
        if self.precise.is_some() && !video_done {
            self.encode_images(None, start, end)?;
        }
        let exported = self.finish(cut.unwrap_or(start))?;
        progress(1.0);
        Ok(exported)
    }

    fn finish(mut self, begin: f64) -> Result<Exported> {
        if let Some(video) = self.precise.as_mut() {
            let writer = &mut self.writer;
            video
                .encoder
                .encode(None, &mut |packet| writer.write(0, packet))?;
        }
        if self.mix.is_some() {
            for position in 0..self.audio.len() {
                self.mix_packet(position, None, begin)?;
            }
            self.flush_mix(true)?;
        }
        let Some(last_image) = self.last_image else {
            return Err(EngineError::ExportEmpty);
        };
        let missing = self.request.end_secs - last_image;
        let exported = Exported {
            late_start_secs: self.late_start,
            missing_secs: (missing > SHORTER_BY_SECS).then_some(missing),
            late_tracks: self.late_tracks(begin),
        };
        if let Some(missing_secs) = exported.missing_secs {
            tracing::warn!(
                source = %self.request.source.display(),
                missing_secs,
                "export plus court que demandé : le clip s'arrête avant la fin de la découpe"
            );
        }
        if let Some(late_start_secs) = exported.late_start_secs {
            tracing::warn!(
                source = %self.request.source.display(),
                late_start_secs,
                "export commencé plus tard que demandé : aucune image lisible avant"
            );
        }
        self.writer.finish()?;
        Ok(exported)
    }

    fn video_packet(
        &mut self,
        mut packet: AVPacket,
        begin: f64,
        start: f64,
        end: f64,
    ) -> Result<bool> {
        if self.precise.is_some() {
            return self.encode_images(Some(&packet), start, end);
        }
        let base = self.video_base;
        if seconds(packet.dts, base) >= end {
            return Ok(true);
        }
        let shown = seconds(packet.pts, base);
        if shown >= start {
            self.last_image = Some(self.last_image.map_or(shown, |last| last.max(shown)));
        }
        let shift = timestamp(begin, base);
        packet.set_pts(packet.pts - shift);
        packet.set_dts(packet.dts - shift);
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
            if at < start {
                continue;
            }
            if at >= end {
                finished = true;
                continue;
            }
            let mut converted = to_encoder_format(&frame, video)?;
            converted.set_pts(timestamp(at - start, base));
            let writer = &mut self.writer;
            video
                .encoder
                .encode(Some(&converted), &mut |packet| writer.write(0, packet))?;
            self.last_image = Some(at);
        }
        Ok(finished)
    }

    fn late_tracks(&self, begin: f64) -> Vec<usize> {
        let Some((mixer, _)) = self.mix.as_ref() else {
            return Vec::new();
        };
        mixer.late_tracks(&self.request.source, begin, |slot| {
            self.request.tracks[slot]
        })
    }

    fn mix_packet(&mut self, position: usize, packet: Option<&AVPacket>, begin: f64) -> Result<()> {
        let base = self.audio[position].time_base;
        let Some((decoder, resampler)) = self.audio[position].decoder.as_mut() else {
            return Ok(());
        };
        let Some((mixer, _)) = self.mix.as_mut() else {
            return Ok(());
        };
        for frame in frames(decoder, packet)? {
            let first = ((seconds(frame.best_effort_timestamp, base) - begin)
                * f64::from(SAMPLE_RATE))
            .round() as i64;
            let samples = interleaved(&frame, resampler)?;
            let gain = bounded_gain(self.request.gains.get(position).copied(), 1.0);
            mixer.add(position, first, &samples, gain);
        }
        self.flush_mix(false)
    }

    fn flush_mix(&mut self, all: bool) -> Result<()> {
        let Some((mixer, encoder)) = self.mix.as_mut() else {
            return Ok(());
        };
        let ready = mixer.take(all);
        let writer = &mut self.writer;
        let stream = 1;
        encoder.encode(&ready, &mut |packet| writer.write(stream, packet))?;
        if all {
            encoder.finish(&mut |packet| writer.write(stream, packet))?;
        }
        Ok(())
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
        .ok_or_else(|| EngineError::Encoder("conversion d'image impossible".into()))?;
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

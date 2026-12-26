use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avcodec::{AVCodecParameters, AVPacket};
use rsmpeg::avutil::AVRational;
use rsmpeg::ffi;

use super::ensure_free_space;
use super::export::{partial_path, publish};
use super::streams::{Stream, Streams};
use crate::decode::{open_input, seconds, timestamp};
use crate::error::{EngineError, JoinDifference, Result};
use crate::mux::{Mp4Writer, MuxStream};
use crate::packets::{Packets, noticed, shift_back, shown_at};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    pub sources: Vec<PathBuf>,
    pub output: PathBuf,
}

// Nothing is encoded again: every clip has to be read with the headers of the first one.
pub fn check_join(sources: &[PathBuf]) -> Result<()> {
    Parts::open(sources).map(|_| ())
}

pub fn join_clips(
    request: &JoinRequest,
    progress: &mut dyn FnMut(f64),
    cancel: &AtomicBool,
) -> Result<()> {
    let parts = Parts::open(&request.sources)?;
    let partial = partial_path(&request.output);
    if let Some(dir) = partial.parent() {
        ensure_free_space(dir, parts.size_bytes()?)?;
    }
    match parts.write(&partial, progress, cancel) {
        Ok(()) => publish(&partial, &request.output),
        Err(error) => {
            std::fs::remove_file(&partial).ok();
            Err(error)
        }
    }
}

struct Clip<'a> {
    path: &'a Path,
    streams: Streams,
}

impl<'a> Clip<'a> {
    fn open(path: &'a Path) -> Result<Self> {
        if !path.is_file() {
            return Err(EngineError::FileMissing);
        }
        let streams = Streams::of(&open_input(path)?);
        streams.video()?;
        Ok(Self { path, streams })
    }

    fn differs_from(&self, first: &Self) -> Result<Option<JoinDifference>> {
        let [own, wanted] = [self.streams.video()?, first.streams.video()?];
        let [image, model] = [own, wanted].map(|video| &video.parameters);
        let sounds = || self.streams.sounds.iter().zip(&first.streams.sounds);
        let difference = if image.codec_id != model.codec_id {
            JoinDifference::Codec
        } else if (image.width, image.height) != (model.width, model.height) {
            JoinDifference::Size
        } else if !own.has_the_fps_of(wanted) {
            JoinDifference::Fps
        } else if image.format != model.format || header(image) != header(model) {
            JoinDifference::Encoder
        } else if self.streams.titles() != first.streams.titles() {
            JoinDifference::Tracks
        } else if sounds().any(|(own, wanted)| !sounds_alike(own, wanted)) {
            JoinDifference::Sound
        } else {
            return Ok(None);
        };
        Ok(Some(difference))
    }

    fn outputs(&self) -> Result<Vec<&Stream>> {
        let video = self.streams.video()?;
        Ok(std::iter::once(video).chain(&self.streams.sounds).collect())
    }
}

// Several clips are read at once: the failure has to say which one it comes from.
fn about(clip: &Path, error: EngineError) -> EngineError {
    let name = clip.file_name().unwrap_or_default();
    EngineError::OfClip {
        clip: name.to_string_lossy().into_owned(),
        error: Box::new(error),
    }
}

fn header(parameters: &AVCodecParameters) -> &[u8] {
    if parameters.extradata.is_null() {
        return &[];
    }
    // SAFETY: FFmpeg allocates `extradata_size` bytes there, and they live as long as the parameters.
    unsafe {
        std::slice::from_raw_parts(
            parameters.extradata,
            parameters.extradata_size.max(0) as usize,
        )
    }
}

fn sounds_alike(own: &Stream, wanted: &Stream) -> bool {
    let kind = |sound: &AVCodecParameters| {
        (
            sound.codec_id,
            sound.sample_rate,
            sound.ch_layout.nb_channels,
        )
    };
    let [own, wanted] = [&own.parameters, &wanted.parameters];
    kind(own) == kind(wanted) && header(own) == header(wanted)
}

struct Parts<'a> {
    clips: Vec<Clip<'a>>,
}

impl<'a> Parts<'a> {
    fn open(sources: &'a [PathBuf]) -> Result<Self> {
        let clips = sources
            .iter()
            .map(|path| Clip::open(path).map_err(|error| about(path, error)));
        let clips = clips.collect::<Result<Vec<_>>>()?;
        let first = clips.first().ok_or(EngineError::ExportEmpty)?;
        for clip in &clips[1..] {
            if let Some(difference) = clip.differs_from(first)? {
                let name = |path: &Path| {
                    let stem = path.file_stem().unwrap_or_default();
                    stem.to_string_lossy().into_owned()
                };
                return Err(EngineError::JoinRefused {
                    difference,
                    clip: name(clip.path),
                    first: name(first.path),
                });
            }
        }
        Ok(Self { clips })
    }

    fn size_bytes(&self) -> Result<u64> {
        let sizes = self.clips.iter().map(|clip| {
            let metadata = clip.path.metadata();
            let metadata = metadata.map_err(|error| about(clip.path, error.into()))?;
            Ok(metadata.len())
        });
        sizes.sum()
    }

    fn write(
        &self,
        partial: &Path,
        progress: &mut dyn FnMut(f64),
        cancel: &AtomicBool,
    ) -> Result<()> {
        let written: Vec<MuxStream> = self.clips[0]
            .outputs()?
            .into_iter()
            .enumerate()
            .map(|(output, stream)| MuxStream {
                title: (output > 0).then(|| stream.title.clone()).flatten(),
                ..stream.copied()
            })
            .collect();
        let mut end_to_end = EndToEnd {
            writer: Mp4Writer::create(partial, &written)?,
            tracks: written
                .iter()
                .map(|stream| Written {
                    time_base: stream.time_base,
                    last: None,
                })
                .collect(),
        };
        let total: f64 = self
            .clips
            .iter()
            .map(|clip| clip.streams.duration_secs)
            .sum();
        let mut offset = 0.0;
        for clip in &self.clips {
            let mut read = |secs: f64| {
                progress(((offset + secs) / total).clamp(0.0, 1.0));
                !cancel.load(Ordering::Relaxed)
            };
            end_to_end.add(clip, offset, &mut read)?;
            offset += clip.streams.duration_secs;
        }
        end_to_end.writer.finish()?;
        progress(1.0);
        Ok(())
    }
}

struct Written {
    time_base: AVRational,
    last: Option<i64>,
}

struct EndToEnd {
    writer: Mp4Writer,
    tracks: Vec<Written>,
}

impl EndToEnd {
    fn add(
        &mut self,
        clip: &Clip,
        offset: f64,
        goes_on: &mut dyn FnMut(f64) -> bool,
    ) -> Result<()> {
        let of_the_clip = |error| about(clip.path, error);
        let input = open_input(clip.path).map_err(of_the_clip)?;
        let video = clip.streams.video()?;
        let expected = input.streams().get(video.index);
        let expected = expected.map_or(0.0, |stream| seconds(stream.duration, stream.time_base));
        let sources = clip.outputs()?;
        let mut packets = Packets::new(input, video.index, video.time_base);
        let mut last_image: f64 = 0.0;
        while let Some(packet) = packets.read().map_err(of_the_clip)? {
            let index = packet.stream_index as usize;
            let Some(output) = sources.iter().position(|source| source.index == index) else {
                continue;
            };
            let at = seconds(shown_at(&packet), sources[output].time_base);
            if output == 0 {
                last_image = last_image.max(at);
                if !goes_on(at) {
                    return Err(EngineError::ExportCancelled);
                }
            }
            self.packet(packet, output, sources[output].time_base, offset)?;
        }
        if noticed(expected - last_image).is_some() {
            let damaged = EngineError::ClipDamaged("its images end before its length");
            return Err(of_the_clip(damaged));
        }
        Ok(())
    }

    fn packet(
        &mut self,
        mut packet: AVPacket,
        output: usize,
        from: AVRational,
        offset: f64,
    ) -> Result<()> {
        let track = &mut self.tracks[output];
        packet.rescale_ts(from, track.time_base);
        let is_sound = output > 0;
        // What an encoder writes ahead of the sound falls on the end of the clip before.
        if is_sound && offset > 0.0 && shown_at(&packet) + packet.duration <= 0 {
            return Ok(());
        }
        shift_back(&mut packet, -timestamp(offset, track.time_base));
        if is_sound && track.last.is_some_and(|last| packet.dts <= last) {
            return Ok(());
        }
        if packet.dts != ffi::AV_NOPTS_VALUE {
            track.last = Some(packet.dts);
        }
        self.writer.write(output, packet)
    }
}

#[cfg(test)]
mod tests;

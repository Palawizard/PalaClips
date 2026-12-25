use std::collections::VecDeque;
use std::path::Path;

use rsmpeg::avcodec::{AVCodecContext, AVCodecParameters, AVPacket};
use rsmpeg::avutil::AVRational;
use rsmpeg::ffi;

use super::damage::Damage;
use super::state::{frame_at, playback_error};
use crate::decode::{Resampler, decoder, interleaved, open_input, readable_frames, seconds};
use crate::encode::Size;
use crate::error::{EngineError, Result};
use crate::packets::Packets;

#[derive(Debug)]
pub enum Item {
    Image(AVPacket),
    Sound {
        track: usize,
        first: i64,
        samples: Vec<f32>,
    },
    End {
        reached_secs: f64,
    },
}

#[derive(Debug, Clone)]
pub struct VideoStream {
    pub parameters: AVCodecParameters,
    pub time_base: AVRational,
}

impl VideoStream {
    pub fn size(&self) -> Size {
        let side = |pixels: i32| pixels.max(1) as u32;
        Size::new(side(self.parameters.width), side(self.parameters.height))
    }
}

struct Track {
    stream: usize,
    time_base: AVRational,
    decoder: Option<AVCodecContext>,
    resampler: Option<Resampler>,
    damage: Damage,
}

impl Track {
    fn new(
        index: usize,
        stream: usize,
        time_base: AVRational,
        opened: Result<AVCodecContext>,
    ) -> Self {
        let decoder = opened
            .map_err(playback_error)
            .inspect_err(|error| {
                tracing::warn!(%error, track = index + 1, "audio track without a decoder, left silent");
            })
            .ok();
        Self {
            stream,
            time_base,
            decoder,
            resampler: None,
            damage: Damage::default(),
        }
    }

    fn decode(&mut self, packet: Option<&AVPacket>) -> (Vec<(i64, Vec<f32>)>, Option<EngineError>) {
        let Some(decoder) = &mut self.decoder else {
            return (Vec::new(), None);
        };
        let readable = readable_frames(decoder, packet);
        let mut error = readable.error;
        let mut heard = Vec::new();
        for frame in &readable.frames {
            let first = frame_at(seconds(frame.best_effort_timestamp, self.time_base));
            match interleaved(frame, &mut self.resampler) {
                Ok(samples) => heard.push((first, samples)),
                Err(unusable) => error = error.or(Some(unusable)),
            }
        }
        (heard, error)
    }

    // Tells when a part that can not be read starts.
    fn note(
        &mut self,
        index: usize,
        at_secs: Option<f64>,
        heard: usize,
        error: Option<&EngineError>,
    ) -> bool {
        let track = index + 1;
        if let Some(packets) = self.damage.readable(heard) {
            tracing::warn!(
                track,
                at_secs,
                packets,
                "the end of the sound can not be read"
            );
        }
        let starts = error.is_some() && self.damage.unreadable(at_secs);
        if let Some(error) = error.filter(|_| starts) {
            tracing::warn!(%error, track, at_secs, "unreadable sound, replaced by silence");
        }
        starts
    }
}

pub struct Reader {
    packets: Packets,
    video_index: usize,
    video: VideoStream,
    tracks: Vec<Track>,
    unreadable_sounds: u64,
    damaged_tracks: Vec<usize>,
    reached_secs: f64,
    ready: VecDeque<Item>,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("tracks", &self.tracks.len())
            .field("ready", &self.ready.len())
            .finish_non_exhaustive()
    }
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Err(EngineError::FileMissing);
        }
        let input = open_input(path)?;
        let mut video = None;
        let mut tracks = Vec::new();
        for (index, stream) in input.streams().iter().enumerate() {
            let parameters = stream.codecpar();
            match parameters.codec_type {
                ffi::AVMEDIA_TYPE_VIDEO if video.is_none() => {
                    video = Some((
                        index,
                        VideoStream {
                            parameters: parameters.clone(),
                            time_base: stream.time_base,
                        },
                    ));
                }
                ffi::AVMEDIA_TYPE_AUDIO => {
                    let opened = decoder(&parameters, stream.time_base);
                    tracks.push(Track::new(tracks.len(), index, stream.time_base, opened));
                }
                _ => {}
            }
        }
        let (video_index, video) = video.ok_or(EngineError::NotAVideo)?;
        Ok(Self {
            packets: Packets::new(input, video_index, video.time_base),
            video_index,
            video,
            tracks,
            unreadable_sounds: 0,
            damaged_tracks: Vec::new(),
            reached_secs: 0.0,
            ready: VecDeque::new(),
        })
    }

    pub fn video(&self) -> &VideoStream {
        &self.video
    }

    pub fn readable_tracks(&self) -> Vec<bool> {
        let tracks = self.tracks.iter();
        tracks.map(|track| track.decoder.is_some()).collect()
    }

    pub fn unreadable_sounds(&self) -> u64 {
        self.unreadable_sounds
    }

    // One entry for each part of a track that could not be read since the last call.
    pub fn take_damaged_tracks(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.damaged_tracks)
    }

    pub fn duration_secs(&self) -> f64 {
        self.packets.input().duration.max(0) as f64 / f64::from(ffi::AV_TIME_BASE)
    }

    pub fn seek(&mut self, to: f64) -> Result<()> {
        let first_image = self.packets.seek_before(to)?;
        if let Some(late_secs) = crate::packets::late_by(first_image, to) {
            tracing::debug!(
                asked_secs = to,
                late_secs,
                "player: first image after the asked position"
            );
        }
        self.ready.clear();
        for (index, track) in self.tracks.iter_mut().enumerate() {
            if let Some(decoder) = &mut track.decoder {
                decoder.flush_buffers();
            }
            track.resampler = None;
            if let Some(packets) = track.damage.forget() {
                tracing::info!(track = index + 1, packets, "unreadable sound left");
            }
        }
        Ok(())
    }

    pub fn read(&mut self) -> Result<Item> {
        loop {
            if let Some(item) = self.ready.pop_front() {
                return Ok(item);
            }
            let Some(packet) = self.packets.read()? else {
                for track in 0..self.tracks.len() {
                    self.decode(track, None);
                }
                self.ready.push_back(Item::End {
                    reached_secs: self.reached_secs,
                });
                continue;
            };
            let stream = packet.stream_index as usize;
            self.advance(stream, &packet);
            if stream == self.video_index {
                return Ok(Item::Image(packet));
            }
            if let Some(track) = self.tracks.iter().position(|track| track.stream == stream) {
                self.decode(track, Some(&packet));
            }
        }
    }

    fn advance(&mut self, stream: usize, packet: &AVPacket) {
        // A wrong date only shows in the pts: the dts always follows the order of the file.
        let start = if packet.dts == ffi::AV_NOPTS_VALUE {
            packet.pts
        } else {
            packet.dts
        };
        if start != ffi::AV_NOPTS_VALUE
            && let Some(stream) = self.packets.input().streams().get(stream)
        {
            let end = start.saturating_add(packet.duration.max(0));
            self.reached_secs = self.reached_secs.max(seconds(end, stream.time_base));
        }
    }

    fn decode(&mut self, index: usize, packet: Option<&AVPacket>) {
        let track = &mut self.tracks[index];
        let at_secs = packet.map(|packet| seconds(packet.pts, track.time_base));
        let (heard, error) = track.decode(packet);
        self.unreadable_sounds += u64::from(error.is_some());
        if track.note(index, at_secs, heard.len(), error.as_ref()) {
            self.damaged_tracks.push(index);
        }
        self.ready
            .extend(heard.into_iter().map(|(first, samples)| Item::Sound {
                track: index,
                first,
                samples,
            }));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::library::{Source, write_source};
    use crate::player::voices::{RATE, Voices};

    fn clip(name: &str, length: i32) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("palaclips-player-tests")
            .join(format!("{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("scratch");
        let file = dir.join("source.mp4");
        write_source(&file, length);
        file
    }

    fn remove(file: &Path) {
        std::fs::remove_dir_all(file.parent().expect("parent")).ok();
    }

    #[test]
    fn one_reading_gives_every_image_and_the_sound_of_every_track() -> Result<()> {
        let file = clip("whole", 3);
        let mut reader = Reader::open(&file)?;
        assert_eq!(reader.readable_tracks(), [true, true]);
        assert!((reader.duration_secs() - 3.0).abs() < 0.1);
        let mut images = 0;
        let mut heard = [0usize; 2];
        loop {
            match reader.read()? {
                Item::Image(_) => images += 1,
                Item::Sound { track, samples, .. } => heard[track] += samples.len() / 2,
                Item::End { reached_secs } => {
                    assert!((reached_secs - 3.0).abs() < 0.1, "{reached_secs}");
                    break;
                }
            }
        }
        drop(reader);
        remove(&file);
        assert_eq!(images, 90);
        for frames in heard {
            assert!(frames.abs_diff(3 * RATE as usize) < 3_000, "{heard:?}");
        }
        Ok(())
    }

    #[test]
    fn a_seek_restarts_on_the_keyframe_before_and_the_sound_covers_the_position() -> Result<()> {
        let file = clip("seek", 5);
        let mut reader = Reader::open(&file)?;
        while !matches!(reader.read()?, Item::End { .. }) {}
        reader.seek(2.5)?;
        let position = (2.5 * f64::from(RATE)) as i64;
        let mut voices = Voices::new(&[1.0, 1.0]);
        voices.seek(position);
        let mut first_image = None;
        loop {
            match reader.read()? {
                Item::Image(packet) => {
                    first_image.get_or_insert((
                        seconds(packet.pts, reader.video().time_base),
                        packet.flags & ffi::AV_PKT_FLAG_KEY as i32 != 0,
                    ));
                }
                Item::Sound {
                    track,
                    first,
                    samples,
                } => voices.push(track, first, &samples),
                Item::End { .. } => break,
            }
        }
        drop(reader);
        remove(&file);
        assert_eq!(first_image, Some((2.0, true)));
        let mut out = vec![0.0; 9_600];
        assert_eq!(voices.read(&mut out), 4_800);
        assert!(out.iter().all(|sample| (sample - 0.4).abs() < 0.05));
        Ok(())
    }

    #[test]
    fn the_sound_after_a_seek_is_at_its_place_in_time() -> Result<()> {
        let file = clip("sound-place", 1);
        Source {
            level: |_, secs| if secs < 2.6 { 0.0 } else { 0.2 },
            ..Source::lasting(5)
        }
        .write(&file);
        let mut reader = Reader::open(&file)?;
        reader.seek(2.5)?;
        let mut voices = Voices::new(&[1.0, 0.0]);
        voices.seek((2.5 * f64::from(RATE)) as i64);
        loop {
            match reader.read()? {
                Item::Sound {
                    track,
                    first,
                    samples,
                } => voices.push(track, first, &samples),
                Item::Image(_) => {}
                Item::End { .. } => break,
            }
        }
        drop(reader);
        remove(&file);
        let mut out = vec![0.0; 2 * RATE as usize / 2];
        assert_eq!(voices.read(&mut out), RATE as usize / 2);
        let start = out.iter().position(|sample| *sample > 0.1).expect("sound") / 2;
        assert!(start.abs_diff(RATE as usize / 10) < 1_024, "{start}");
        Ok(())
    }

    #[test]
    fn a_missing_file_is_an_error() {
        assert!(Reader::open(Path::new("Z:/absent/clip.mp4")).is_err());
    }

    #[test]
    fn a_track_without_a_decoder_stays_silent_at_its_place() -> Result<()> {
        let file = clip("unknown-codec", 2);
        let mut bytes = std::fs::read(&file)?;
        for name in [b"mp4a", b"esds"] {
            let found = bytes
                .windows(4)
                .enumerate()
                .filter(|(_, window)| window == name);
            let places: Vec<usize> = found.map(|(at, _)| at).collect();
            let at = places[places.len() - 2];
            bytes[at..at + 4].copy_from_slice(b"zzzz");
        }
        std::fs::write(&file, bytes)?;
        let mut reader = Reader::open(&file)?;
        assert_eq!(reader.readable_tracks(), [false, true]);
        let mut heard = [0usize; 2];
        loop {
            match reader.read()? {
                Item::Sound { track, samples, .. } => heard[track] += samples.len(),
                Item::Image(_) => {}
                Item::End { .. } => break,
            }
        }
        drop(reader);
        remove(&file);
        assert_eq!(heard[0], 0);
        assert!(heard[1] > RATE as usize);
        Ok(())
    }

    #[test]
    fn a_damaged_sound_packet_does_not_stop_the_clip() -> Result<()> {
        let file = clip("damaged", 3);
        let mut reader = Reader::open(&file)?;
        let mut sounds = 0;
        let (position, size) = loop {
            let packet = reader.packets.read()?.expect("packet");
            if packet.stream_index as usize == reader.tracks[0].stream {
                sounds += 1;
                if sounds == 40 {
                    break (packet.pos as usize, packet.size as usize);
                }
            }
        };
        drop(reader);
        let mut bytes = std::fs::read(&file)?;
        bytes[position..position + size].fill(0xFF);
        std::fs::write(&file, bytes)?;
        let mut reader = Reader::open(&file)?;
        let mut heard = [0usize; 2];
        loop {
            match reader.read()? {
                Item::Sound { track, samples, .. } => heard[track] += samples.len() / 2,
                Item::Image(_) => {}
                Item::End { .. } => break,
            }
        }
        assert_eq!(reader.unreadable_sounds(), 1);
        assert_eq!(reader.take_damaged_tracks(), [0]);
        assert!(reader.take_damaged_tracks().is_empty(), "told once");
        drop(reader);
        remove(&file);
        assert!(
            heard[0] < heard[1] && heard[1] - heard[0] < 5_000,
            "{heard:?}"
        );
        Ok(())
    }

    #[test]
    fn a_file_without_images_is_refused() {
        let file = clip("sound-only", 1);
        let (rate, samples) = (8_000u32, vec![0u8; 8_000]);
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1u16, 1].map(u16::to_le_bytes).concat());
        wav.extend([rate, rate].map(u32::to_le_bytes).concat());
        wav.extend([1u16, 8].map(u16::to_le_bytes).concat());
        wav.extend(b"data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::write(&file, wav).expect("write");
        assert!(matches!(Reader::open(&file), Err(EngineError::NotAVideo)));
        std::fs::write(&file, "not a clip").expect("write");
        assert!(matches!(Reader::open(&file), Err(EngineError::Read(_))));
        remove(&file);
    }
}

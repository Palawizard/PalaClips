use std::collections::VecDeque;
use std::path::Path;

use rsmpeg::avcodec::{AVCodecContext, AVCodecParameters, AVPacket};
use rsmpeg::avformat::AVFormatContextInput;
use rsmpeg::avutil::AVRational;
use rsmpeg::ffi;

use super::damage::Damage;
use super::state::{frame_at, playback_error};
use crate::decode::{
    Resampler, decoder, ffmpeg_error, interleaved, open_input, readable_frames, seconds, timestamp,
};
use crate::encode::Size;
use crate::error::{EngineError, Result};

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
                tracing::warn!(%error, track = index + 1, "piste audio sans décodeur, laissée muette");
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

    fn note(
        &mut self,
        index: usize,
        at_secs: Option<f64>,
        heard: usize,
        error: Option<&EngineError>,
    ) {
        let track = index + 1;
        if let Some(packets) = self.damage.readable(heard) {
            tracing::warn!(track, at_secs, packets, "fin du son illisible");
        }
        if let Some(error) = error
            && self.damage.unreadable(at_secs)
        {
            tracing::warn!(%error, track, at_secs, "son illisible, remplacé par du silence");
        }
    }
}

const MOST_JUMPS_BACK: usize = 4;

pub struct Reader {
    input: AVFormatContextInput,
    video_index: usize,
    video: VideoStream,
    tracks: Vec<Track>,
    unreadable_sounds: u64,
    reached_secs: f64,
    pending: VecDeque<AVPacket>,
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
            input,
            video_index,
            video,
            tracks,
            unreadable_sounds: 0,
            reached_secs: 0.0,
            pending: VecDeque::new(),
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

    pub fn duration_secs(&self) -> f64 {
        self.input.duration.max(0) as f64 / f64::from(ffi::AV_TIME_BASE)
    }

    pub fn seek(&mut self, to: f64) -> Result<()> {
        self.jump_before(timestamp(to.max(0.0), self.video.time_base))?;
        self.ready.clear();
        for (index, track) in self.tracks.iter_mut().enumerate() {
            if let Some(decoder) = &mut track.decoder {
                decoder.flush_buffers();
            }
            track.resampler = None;
            if let Some(packets) = track.damage.forget() {
                tracing::info!(track = index + 1, packets, "son illisible quitté");
            }
        }
        Ok(())
    }

    fn jump_before(&mut self, target: i64) -> Result<()> {
        self.jump(target)?;
        let mut landed = self.next_image()?;
        for _ in 0..MOST_JUMPS_BACK {
            // A jump follows the dts: with reordered images, this keyframe may come after the target.
            let Some((pts, dts)) = landed else {
                break;
            };
            if pts <= target || dts == ffi::AV_NOPTS_VALUE {
                break;
            }
            if let Err(error) = self.jump(dts - 1) {
                let target_secs = seconds(target, self.video.time_base);
                let found_secs = seconds(pts, self.video.time_base);
                tracing::warn!(%error, target_secs, found_secs, "image clé précédente introuvable");
                return self.jump(target);
            }
            landed = self.next_image()?.filter(|(_, earlier)| *earlier < dts);
        }
        Ok(())
    }

    fn jump(&mut self, to: i64) -> Result<()> {
        self.pending.clear();
        let flags = ffi::AVSEEK_FLAG_BACKWARD as i32;
        self.input
            .seek(self.video_index as i32, to, flags)
            .map_err(ffmpeg_error)
    }

    fn next_image(&mut self) -> Result<Option<(i64, i64)>> {
        while let Some(packet) = self.input.read_packet().map_err(ffmpeg_error)? {
            let image = (packet.stream_index as usize == self.video_index)
                .then_some((packet.pts, packet.dts));
            self.pending.push_back(packet);
            if image.is_some() {
                return Ok(image);
            }
        }
        Ok(None)
    }

    fn next_packet(&mut self) -> Result<Option<AVPacket>> {
        match self.pending.pop_front() {
            Some(packet) => Ok(Some(packet)),
            None => self.input.read_packet().map_err(ffmpeg_error),
        }
    }

    pub fn read(&mut self) -> Result<Item> {
        loop {
            if let Some(item) = self.ready.pop_front() {
                return Ok(item);
            }
            let Some(packet) = self.next_packet()? else {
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
            && let Some(stream) = self.input.streams().get(stream)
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
        track.note(index, at_secs, heard.len(), error.as_ref());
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
            level: |secs| if secs < 2.6 { 0.0 } else { 0.2 },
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
            let packet = reader.input.read_packet().map_err(ffmpeg_error)?;
            let packet = packet.expect("packet");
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

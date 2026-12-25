use std::path::Path;

use rsmpeg::avcodec::{AVCodecContext, AVPacket};
use rsmpeg::avutil::AVRational;

use super::mixer::Mixer;
use super::streams::Stream;
use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::config::AudioCodec;
use crate::decode::{Resampler, decoder, frames, interleaved, seconds, timestamp};
use crate::encode::SoundEncoder;
use crate::error::{EngineError, Result};
use crate::mux::{Mp4Writer, MuxStream};
use crate::packets::{shift_back, shown_at};

const LEAD_SECS: f64 = 0.03;

#[derive(Debug, Clone, Copy)]
pub(super) struct Part {
    pub(super) begin: f64,
    pub(super) end: f64,
}

#[derive(Debug, Clone)]
pub(super) struct MixedTrack {
    pub(super) title: Option<String>,
    pub(super) inputs: Vec<(usize, f32)>,
}

struct Input {
    stream: usize,
    time_base: AVRational,
    done: bool,
}

impl Input {
    fn of(sound: &Stream) -> Self {
        Self {
            stream: sound.index,
            time_base: sound.time_base,
            done: false,
        }
    }

    fn is_wanted(&mut self, packet: &AVPacket, end: f64) -> bool {
        self.done |= self.date_of(packet) >= end;
        !self.done
    }

    fn date_of(&self, packet: &AVPacket) -> f64 {
        seconds(shown_at(packet), self.time_base)
    }

    fn starts_in(&self, packet: &AVPacket, begin: f64) -> bool {
        begin <= 0.0 || self.date_of(packet) + LEAD_SECS >= begin
    }
}

struct Voice {
    input: Input,
    decoder: AVCodecContext,
    resampler: Option<Resampler>,
    track: usize,
    gain: f32,
}

struct Mix {
    voices: Vec<Voice>,
    mixer: Mixer,
    encoder: SoundEncoder,
}

impl Mix {
    fn open(sounds: &[Stream], chosen: &[(usize, f32)], kbps: u32) -> Result<Self> {
        let voices = chosen.iter().map(|(track, gain)| {
            let sound = sound_of(sounds, *track)?;
            Ok(Voice {
                input: Input::of(sound),
                decoder: decoder(&sound.parameters, sound.time_base)?,
                resampler: None,
                track: *track,
                gain: *gain,
            })
        });
        Ok(Self {
            voices: voices.collect::<Result<Vec<_>>>()?,
            mixer: Mixer::new(chosen.len()),
            encoder: SoundEncoder::open(AudioCodec::Aac, SAMPLE_RATE, CHANNELS, kbps)?,
        })
    }

    fn decode(&mut self, slot: usize, packet: Option<&AVPacket>, begin: f64) -> Result<()> {
        let voice = &mut self.voices[slot];
        for frame in frames(&mut voice.decoder, packet)? {
            let at = seconds(frame.best_effort_timestamp, voice.input.time_base) - begin;
            let first = (at * f64::from(SAMPLE_RATE)).round() as i64;
            let samples = interleaved(&frame, &mut voice.resampler)?;
            self.mixer.add(slot, first, &samples, voice.gain);
        }
        Ok(())
    }

    fn write(&mut self, all: bool, output: usize, writer: &mut Mp4Writer) -> Result<()> {
        let mut write = |packet| writer.write(output, packet);
        self.encoder.encode(&self.mixer.take(all), &mut write)?;
        if all {
            self.encoder.finish(&mut write)?;
        }
        Ok(())
    }
}

enum Track {
    Copied(Input),
    Mixed(Mix),
}

// The sound tracks of a written file: the image takes the first place, they come after.
pub(super) struct Sounds {
    tracks: Vec<Track>,
    written: Vec<MuxStream>,
}

impl Sounds {
    pub(super) fn copied(sounds: &[Stream], tracks: &[usize]) -> Result<Self> {
        let chosen = tracks.iter().map(|track| sound_of(sounds, *track));
        let chosen = chosen.collect::<Result<Vec<_>>>()?;
        Ok(Self {
            written: chosen.iter().map(|sound| sound.copied()).collect(),
            tracks: chosen
                .into_iter()
                .map(|sound| Track::Copied(Input::of(sound)))
                .collect(),
        })
    }

    pub(super) fn mixed(sounds: &[Stream], tracks: Vec<MixedTrack>, kbps: u32) -> Result<Self> {
        let mut opened = Self {
            tracks: Vec::new(),
            written: Vec::new(),
        };
        for track in tracks {
            let mix = Mix::open(sounds, &track.inputs, kbps)?;
            opened.written.push(MuxStream {
                codec_parameters: mix.encoder.codec_parameters(),
                time_base: mix.encoder.time_base(),
                frame_rate: None,
                title: track.title,
            });
            opened.tracks.push(Track::Mixed(mix));
        }
        Ok(opened)
    }

    pub(super) fn written(&self) -> &[MuxStream] {
        &self.written
    }

    pub(super) fn packet(
        &mut self,
        mut packet: AVPacket,
        part: Part,
        writer: &mut Mp4Writer,
    ) -> Result<()> {
        let stream = packet.stream_index as usize;
        for (position, track) in self.tracks.iter_mut().enumerate() {
            let output = position + 1;
            match track {
                Track::Copied(input) if input.stream == stream => {
                    if input.is_wanted(&packet, part.end) && input.starts_in(&packet, part.begin) {
                        shift_back(&mut packet, timestamp(part.begin, input.time_base));
                        writer.write(output, packet)?;
                    }
                    break;
                }
                Track::Copied(_) => {}
                Track::Mixed(mix) => {
                    let mut voices = mix.voices.iter_mut();
                    let Some(slot) = voices.position(|voice| voice.input.stream == stream) else {
                        continue;
                    };
                    if mix.voices[slot].input.is_wanted(&packet, part.end) {
                        mix.decode(slot, Some(&packet), part.begin)?;
                        mix.write(false, output, writer)?;
                    }
                    break;
                }
            }
        }
        Ok(())
    }

    pub(super) fn are_done(&self) -> bool {
        self.tracks.iter().all(|track| match track {
            Track::Copied(input) => input.done,
            Track::Mixed(mix) => mix.voices.iter().all(|voice| voice.input.done),
        })
    }

    pub(super) fn finish(&mut self, begin: f64, writer: &mut Mp4Writer) -> Result<()> {
        for (position, track) in self.tracks.iter_mut().enumerate() {
            if let Track::Mixed(mix) = track {
                for slot in 0..mix.voices.len() {
                    mix.decode(slot, None, begin)?;
                }
                mix.write(true, position + 1, writer)?;
            }
        }
        Ok(())
    }

    pub(super) fn late(&self, source: &Path, begin: f64) -> Vec<usize> {
        let mut late = Vec::new();
        for track in &self.tracks {
            if let Track::Mixed(mix) = track {
                late.extend(
                    mix.mixer
                        .late_tracks(source, begin, |slot| mix.voices[slot].track),
                );
            }
        }
        late.sort_unstable();
        late
    }

    #[cfg(test)]
    pub(super) fn lose_sound_of(&mut self, output: usize, slot: usize) {
        let Track::Mixed(mix) = &mut self.tracks[output] else {
            panic!("a copied track is not mixed");
        };
        mix.mixer.lose_sound_of(slot);
    }
}

fn sound_of(sounds: &[Stream], track: usize) -> Result<&Stream> {
    sounds.get(track).ok_or(EngineError::NoStream)
}

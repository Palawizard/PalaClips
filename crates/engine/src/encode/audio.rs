use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters, AVPacket};
use rsmpeg::avutil::{AVChannelLayout, AVFrame, AVRational, ra};
use rsmpeg::error::RsmpegError;
use rsmpeg::ffi;

use super::log::route_ffmpeg_logs;
use crate::config::AudioCodec;
use crate::error::{EngineError, Result};

pub struct SoundEncoder {
    codec: AudioCodec,
    context: AVCodecContext,
    channels: usize,
    frame_size: usize,
    pending: Vec<f32>,
    next_pts: i64,
}

impl std::fmt::Debug for SoundEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundEncoder")
            .field("codec", &self.codec)
            .field("frame_size", &self.frame_size)
            .field("next_pts", &self.next_pts)
            .finish_non_exhaustive()
    }
}

impl SoundEncoder {
    pub fn open(codec: AudioCodec, sample_rate: u32, channels: usize, kbps: u32) -> Result<Self> {
        route_ffmpeg_logs();
        let found = AVCodec::find_encoder_by_name(encoder_name(codec)).ok_or_else(|| {
            EngineError::Encoder(format!("FFmpeg has no {} encoder", codec.label()))
        })?;
        let mut context = AVCodecContext::new(&found);
        context.set_sample_fmt(sample_format(codec));
        context.set_sample_rate(sample_rate as i32);
        context.set_ch_layout(AVChannelLayout::from_nb_channels(channels as i32).into_inner());
        context.set_bit_rate(i64::from(kbps) * 1_000);
        context.set_time_base(ra(1, sample_rate as i32));
        context.set_flags(context.flags | ffi::AV_CODEC_FLAG_GLOBAL_HEADER as i32);
        context
            .open(None)
            .map_err(|error| encoder_error(codec, error))?;
        let frame_size = context.frame_size.max(1) as usize;
        Ok(Self {
            codec,
            context,
            channels,
            frame_size,
            pending: Vec::with_capacity(frame_size * channels * 2),
            next_pts: 0,
        })
    }

    pub fn codec_parameters(&self) -> AVCodecParameters {
        self.context.extract_codecpar()
    }

    pub fn time_base(&self) -> AVRational {
        self.context.time_base
    }

    pub fn priming_samples(&self) -> i64 {
        i64::from(self.context.initial_padding)
    }

    pub fn encode(
        &mut self,
        interleaved: &[f32],
        on_packet: &mut impl FnMut(AVPacket) -> Result<()>,
    ) -> Result<()> {
        self.pending.extend_from_slice(interleaved);
        let frame_len = self.frame_size * self.channels;
        let mut start = 0;
        while self.pending.len() - start >= frame_len {
            self.send(start, self.frame_size, on_packet)?;
            start += frame_len;
        }
        self.pending.drain(..start);
        Ok(())
    }

    pub fn finish(&mut self, on_packet: &mut impl FnMut(AVPacket) -> Result<()>) -> Result<()> {
        let remaining = self.pending.len() / self.channels;
        if remaining > 0 {
            self.send(0, remaining, on_packet)?;
            self.pending.clear();
        }
        self.context
            .send_frame(None)
            .map_err(|error| encoder_error(self.codec, error))?;
        self.drain(on_packet)
    }

    fn send(
        &mut self,
        start: usize,
        samples: usize,
        on_packet: &mut impl FnMut(AVPacket) -> Result<()>,
    ) -> Result<()> {
        let mut frame = AVFrame::new();
        frame.set_format(self.context.sample_fmt);
        frame.set_sample_rate(self.context.sample_rate);
        frame.set_ch_layout(AVChannelLayout::from_nb_channels(self.channels as i32).into_inner());
        frame.set_nb_samples(samples as i32);
        frame.set_pts(self.next_pts);
        frame
            .alloc_buffer()
            .map_err(|error| encoder_error(self.codec, error))?;
        let source = &self.pending[start..start + samples * self.channels];
        if self.context.sample_fmt == ffi::AV_SAMPLE_FMT_FLT {
            let plane = frame.data_mut()[0].cast::<f32>();
            // SAFETY: av_frame_get_buffer allocated `samples` f32 values per channel in the only FLT plane.
            unsafe { plane.copy_from_nonoverlapping(source.as_ptr(), source.len()) };
        } else {
            for channel in 0..self.channels {
                let plane = frame.data_mut()[channel].cast::<f32>();
                for (index, frame_samples) in source.chunks_exact(self.channels).enumerate() {
                    // SAFETY: av_frame_get_buffer allocated `samples` f32 values per FLTP plane.
                    unsafe { plane.add(index).write(frame_samples[channel]) };
                }
            }
        }
        self.next_pts += samples as i64;
        self.context
            .send_frame(Some(&frame))
            .map_err(|error| encoder_error(self.codec, error))?;
        self.drain(on_packet)
    }

    fn drain(&mut self, on_packet: &mut impl FnMut(AVPacket) -> Result<()>) -> Result<()> {
        loop {
            match self.context.receive_packet() {
                Ok(packet) => on_packet(packet)?,
                Err(RsmpegError::EncoderDrainError | RsmpegError::EncoderFlushedError) => {
                    return Ok(());
                }
                Err(error) => return Err(encoder_error(self.codec, error)),
            }
        }
    }
}

// By name: the default Opus encoder of FFmpeg is its own experimental one.
fn encoder_name(codec: AudioCodec) -> &'static std::ffi::CStr {
    match codec {
        AudioCodec::Aac => c"aac",
        AudioCodec::Opus => c"libopus",
    }
}

fn sample_format(codec: AudioCodec) -> ffi::AVSampleFormat {
    match codec {
        AudioCodec::Aac => ffi::AV_SAMPLE_FMT_FLTP,
        AudioCodec::Opus => ffi::AV_SAMPLE_FMT_FLT,
    }
}

fn encoder_error(codec: AudioCodec, error: RsmpegError) -> EngineError {
    EngineError::Encoder(format!("{}: {error}", codec.label()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AUDIO_KBPS;

    fn sound() -> Vec<f32> {
        let mut noise = 1_u32;
        let samples = (0..48_000 * 2).map(|_| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 16) as f32 / 65_536.0 - 0.5
        });
        samples.collect()
    }

    fn measured_kbps(codec: AudioCodec, kbps: u32) -> Result<f64> {
        let mut encoder = SoundEncoder::open(codec, 48_000, 2, kbps)?;
        let mut bytes = 0;
        let mut count = |packet: AVPacket| {
            bytes += packet.size;
            Ok(())
        };
        encoder.encode(&sound(), &mut count)?;
        encoder.finish(&mut count)?;
        Ok(f64::from(bytes) * 8.0 / 1_000.0)
    }

    #[test]
    fn the_sound_weighs_what_its_bitrate_says() -> Result<()> {
        for codec in AudioCodec::ALL {
            for asked in [*AUDIO_KBPS.start(), 192, *AUDIO_KBPS.end()] {
                let measured = measured_kbps(codec, asked)?;
                let share = measured / f64::from(asked);
                assert!((0.8..1.2).contains(&share), "{codec:?} {asked}: {measured}");
            }
        }
        Ok(())
    }

    #[test]
    fn the_packets_cover_every_input_sample() -> Result<()> {
        for codec in AudioCodec::ALL {
            let mut encoder = SoundEncoder::open(codec, 48_000, 2, 192)?;
            let mut packets = Vec::new();
            let tone: Vec<f32> = (0..48_000 * 2)
                .map(|index| ((index / 2) as f32 * 0.05).sin() * 0.5)
                .collect();
            let mut keep = |packet: AVPacket| {
                packets.push((packet.pts, packet.duration));
                Ok(())
            };
            for chunk in tone.chunks(1_000) {
                encoder.encode(chunk, &mut keep)?;
            }
            encoder.finish(&mut keep)?;
            assert_eq!(packets[0].0, -encoder.priming_samples(), "{codec:?}");
            let end = packets.last().map(|(pts, duration)| pts + duration);
            assert!(end >= Some(48_000), "{codec:?}: {end:?}");
            let packet = codec.packet().to_timebase(1, 48_000);
            assert!(packets.windows(2).all(|two| two[1].0 - two[0].0 == packet));
        }
        Ok(())
    }
}

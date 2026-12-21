use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avcodec::{AVCodecContext, AVPacket};
use rsmpeg::avfilter::{AVFilter, AVFilterGraph, AVFilterInOut};
use rsmpeg::avutil::{AVFrame, AVRational, ra};
use rsmpeg::error::RsmpegError;
use rsmpeg::ffi;

use super::super::compress_audio::audio_layout;
use super::super::mixer::Mixer;
use super::super::stream_title;
use super::{CompressPlan, CompressRequest, SourceInfo};
use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::config::EncoderChoice;
use crate::decode::{
    Resampler, decoder, ffmpeg_error, frames, interleaved, open_input, seconds, timestamp,
};
use crate::encode::{AacEncoder, EncoderInfo, Size, SystemFrameEncoder, pick_encoder};
use crate::error::{EngineError, Result};
use crate::mux::{Mp4Writer, MuxStream};
use crate::packets::{Packets, late_by};

fn pixel_format_name(format: ffi::AVPixelFormat) -> Result<String> {
    // SAFETY: av_get_pix_fmt_name returns a static string or null for an unknown format.
    let name = unsafe { ffi::av_get_pix_fmt_name(format) };
    if name.is_null() {
        return Err(EngineError::Encoder("format d'image inconnu".into()));
    }
    // SAFETY: checked non-null above; the string is static and nul-terminated.
    Ok(unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned())
}

const TONEMAP: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,";

struct VideoChain {
    graph: AVFilterGraph,
}

impl VideoChain {
    fn open(
        decoder: &AVCodecContext,
        time_base: AVRational,
        hdr: bool,
        plan: &CompressPlan,
        format: ffi::AVPixelFormat,
    ) -> Result<Self> {
        let graph = AVFilterGraph::new();
        let args = CString::new(format!(
            "video_size={}x{}:pix_fmt={}:time_base={}/{}:pixel_aspect=1/1",
            decoder.width, decoder.height, decoder.pix_fmt, time_base.num, time_base.den
        ))
        .map_err(|_| EngineError::Encoder("paramètres de filtre invalides".into()))?;
        let buffer = AVFilter::get_by_name(c"buffer")
            .ok_or_else(|| EngineError::Encoder("filtre buffer absent".into()))?;
        let sink = AVFilter::get_by_name(c"buffersink")
            .ok_or_else(|| EngineError::Encoder("filtre buffersink absent".into()))?;
        {
            let mut source_context = graph
                .create_filter_context(&buffer, c"in", Some(&args))
                .map_err(ffmpeg_error)?;
            let mut sink_context = graph
                .create_filter_context(&sink, c"out", None)
                .map_err(ffmpeg_error)?;
            let spec = CString::new(format!(
                "{}fps={},scale={}:{}:flags=bicubic,format={}",
                if hdr { TONEMAP } else { "" },
                plan.fps,
                plan.width,
                plan.height,
                pixel_format_name(format)?
            ))
            .map_err(|_| EngineError::Encoder("filtre invalide".into()))?;
            let outputs = AVFilterInOut::new(c"in", &mut source_context, 0);
            let inputs = AVFilterInOut::new(c"out", &mut sink_context, 0);
            graph
                .parse_ptr(&spec, Some(inputs), Some(outputs))
                .map_err(ffmpeg_error)?;
            graph.config().map_err(ffmpeg_error)?;
        }
        Ok(Self { graph })
    }

    fn push(&mut self, frame: Option<AVFrame>) -> Result<Vec<AVFrame>> {
        let mut source = self
            .graph
            .get_filter(c"in")
            .ok_or_else(|| EngineError::Encoder("filtre d'entrée perdu".into()))?;
        source
            .buffersrc_add_frame(frame, None)
            .map_err(ffmpeg_error)?;
        let mut sink = self
            .graph
            .get_filter(c"out")
            .ok_or_else(|| EngineError::Encoder("filtre de sortie perdu".into()))?;
        let mut out = Vec::new();
        loop {
            match sink.buffersink_get_frame(None) {
                Ok(frame) => out.push(frame),
                Err(RsmpegError::BufferSinkDrainError | RsmpegError::BufferSinkEofError) => {
                    return Ok(out);
                }
                Err(error) => return Err(ffmpeg_error(error)),
            }
        }
    }
}

struct AudioIn {
    stream: usize,
    time_base: AVRational,
    decoder: AVCodecContext,
    resampler: Option<Resampler>,
    track: usize,
    output: usize,
    slot: usize,
    gain: f32,
    done: bool,
}

pub(super) struct AudioOut {
    pub(super) mixer: Mixer,
    encoder: AacEncoder,
}

pub(super) struct Encode {
    packets: Packets,
    writer: Mp4Writer,
    video: usize,
    video_base: AVRational,
    decoder: AVCodecContext,
    chain: VideoChain,
    encoder: SystemFrameEncoder,
    inputs: Vec<AudioIn>,
    pub(super) outputs: Vec<AudioOut>,
    start: f64,
    end: f64,
    threads_lowered: bool,
    source: PathBuf,
    late_start: Option<f64>,
}

impl Encode {
    #[expect(clippy::too_many_arguments, clippy::too_many_lines)]
    pub(super) fn open(
        request: &CompressRequest,
        source: &SourceInfo,
        plan: &CompressPlan,
        encoders: &[EncoderInfo],
        start: f64,
        end: f64,
        partial: &Path,
    ) -> Result<Self> {
        let input = open_input(&request.source)?;
        let streams: Vec<(
            ffi::AVMediaType,
            rsmpeg::avcodec::AVCodecParameters,
            AVRational,
            Option<String>,
        )> = input
            .streams()
            .iter()
            .map(|stream| {
                (
                    stream.codecpar().codec_type,
                    stream.codecpar().clone(),
                    stream.time_base,
                    stream_title(stream),
                )
            })
            .collect();
        let video = streams
            .iter()
            .position(|(kind, ..)| *kind == ffi::AVMEDIA_TYPE_VIDEO)
            .ok_or(EngineError::NotAVideo)?;
        let (_, video_parameters, video_base, _) = &streams[video];
        let decoder = decoder(video_parameters, *video_base)?;
        let codec = request.codec.video_codec();
        let chosen = pick_encoder(encoders, codec, EncoderChoice::Auto)
            .or_else(|_| pick_encoder(encoders, codec, EncoderChoice::Cpu))?;
        let fps = plan.fps.max(1) as i32;
        let encoder = SystemFrameEncoder::open(
            &chosen.name,
            Size::new(plan.width, plan.height),
            ra(1, fps),
            ra(fps, 1),
            plan.video_kbps,
        )?;
        let chain = VideoChain::open(
            &decoder,
            *video_base,
            source.hdr,
            plan,
            encoder.pixel_format(),
        )?;
        tracing::info!(encoder = %chosen.name, hdr = source.hdr, "compression : encodeur choisi");
        let mut video_parameters = encoder.codec_parameters();
        // SAFETY: plain field writes on an owned AVCodecParameters copy before the muxer reads it.
        unsafe {
            let raw = &mut *video_parameters.as_mut_ptr();
            raw.color_primaries = ffi::AVCOL_PRI_BT709;
            raw.color_trc = ffi::AVCOL_TRC_BT709;
            raw.color_space = ffi::AVCOL_SPC_BT709;
            raw.color_range = ffi::AVCOL_RANGE_MPEG;
        }
        let mut specs = vec![MuxStream {
            codec_parameters: video_parameters,
            time_base: ra(1, fps),
            frame_rate: Some(plan.fps),
            title: None,
        }];
        let audio_streams: Vec<usize> = streams
            .iter()
            .enumerate()
            .filter(|(_, (kind, ..))| *kind == ffi::AVMEDIA_TYPE_AUDIO)
            .map(|(index, _)| index)
            .collect();
        let layout = audio_layout(
            audio_streams.len(),
            request.all_tracks,
            request.audio.as_ref(),
        );
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        for (output, chosen) in layout.iter().enumerate() {
            let title_track = if chosen.len() == 1 { chosen[0].0 } else { 0 };
            let encoder = AacEncoder::open_with_bitrate(
                SAMPLE_RATE,
                CHANNELS,
                i64::from(plan.audio_kbps) * 1_000,
            )?;
            specs.push(MuxStream {
                codec_parameters: encoder.codec_parameters(),
                time_base: encoder.time_base(),
                frame_rate: None,
                title: streams[audio_streams[title_track]].3.clone(),
            });
            outputs.push(AudioOut {
                mixer: Mixer::new(chosen.len()),
                encoder,
            });
            for (slot, (track, gain)) in chosen.iter().enumerate() {
                let stream = audio_streams[*track];
                let (_, parameters, base, _) = &streams[stream];
                inputs.push(AudioIn {
                    stream,
                    time_base: *base,
                    decoder: crate::decode::decoder(parameters, *base)?,
                    resampler: None,
                    track: *track,
                    output,
                    slot,
                    gain: *gain,
                    done: false,
                });
            }
        }
        let mut packets = Packets::new(input, video, *video_base);
        let late_start = late_by(packets.seek_before(start)?, start);
        Ok(Self {
            late_start,
            writer: Mp4Writer::create(partial, &specs)?,
            packets,
            video,
            video_base: *video_base,
            decoder,
            chain,
            encoder,
            inputs,
            outputs,
            start,
            end,
            threads_lowered: false,
            source: request.source.clone(),
        })
    }

    pub(super) fn run(
        mut self,
        progress: &mut dyn FnMut(f64),
        cancel: &AtomicBool,
    ) -> Result<(Vec<usize>, Option<f64>)> {
        let mut video_done = false;
        while let Some(packet) = self.packets.read()? {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::CompressCancelled);
            }
            let stream = packet.stream_index as usize;
            if stream == self.video {
                if !video_done {
                    video_done = self.video_packet(Some(&packet), progress)?;
                }
            } else if let Some(position) =
                self.inputs.iter().position(|input| input.stream == stream)
            {
                self.audio_packet(position, Some(&packet))?;
            }
            if video_done && self.inputs.iter().all(|input| input.done) {
                break;
            }
        }
        if !video_done {
            self.video_packet(None, progress)?;
        }
        let filtered = self.chain.push(None)?;
        self.encode_frames(filtered)?;
        let writer = &mut self.writer;
        self.encoder
            .encode(None, &mut |packet| writer.write(0, packet))?;
        for position in 0..self.inputs.len() {
            self.audio_packet(position, None)?;
        }
        for position in 0..self.outputs.len() {
            let output = &mut self.outputs[position];
            let ready = output.mixer.take(true);
            let index = position + 1;
            let writer = &mut self.writer;
            output
                .encoder
                .encode(&ready, &mut |packet| writer.write(index, packet))?;
            output
                .encoder
                .finish(&mut |packet| writer.write(index, packet))?;
        }
        progress(1.0);
        let late_tracks = self.late_tracks();
        self.writer.finish()?;
        Ok((late_tracks, self.late_start))
    }

    pub(super) fn late_tracks(&self) -> Vec<usize> {
        let mut late = Vec::new();
        for (output, audio) in self.outputs.iter().enumerate() {
            let mixed = self.inputs.iter().filter(|input| input.output == output);
            let tracks: Vec<(usize, usize)> =
                mixed.map(|input| (input.slot, input.track)).collect();
            late.extend(audio.mixer.late_tracks(&self.source, self.start, |slot| {
                let found = tracks.iter().find(|(known, _)| *known == slot);
                found.map_or(slot, |(_, track)| *track)
            }));
        }
        late.sort_unstable();
        late.dedup();
        late
    }

    fn video_packet(
        &mut self,
        packet: Option<&AVPacket>,
        progress: &mut dyn FnMut(f64),
    ) -> Result<bool> {
        let mut finished = false;
        let mut keep = Vec::new();
        for mut frame in frames(&mut self.decoder, packet)? {
            let at = seconds(frame.best_effort_timestamp, self.video_base);
            if at < self.start {
                continue;
            }
            if at >= self.end {
                finished = true;
                continue;
            }
            progress(((at - self.start) / (self.end - self.start)).clamp(0.0, 1.0));
            frame.set_pts(timestamp(at - self.start, self.video_base));
            keep.push(frame);
        }
        if !keep.is_empty() && !std::mem::replace(&mut self.threads_lowered, true) {
            crate::encode::threads::lower_encoder_threads();
        }
        for frame in keep {
            let filtered = self.chain.push(Some(frame))?;
            self.encode_frames(filtered)?;
        }
        Ok(finished)
    }

    fn encode_frames(&mut self, filtered: Vec<AVFrame>) -> Result<()> {
        let writer = &mut self.writer;
        for frame in filtered {
            self.encoder
                .encode(Some(&frame), &mut |packet| writer.write(0, packet))?;
        }
        Ok(())
    }

    fn audio_packet(&mut self, position: usize, packet: Option<&AVPacket>) -> Result<()> {
        let start = self.start;
        let end = self.end;
        let input = &mut self.inputs[position];
        if input.done && packet.is_some() {
            return Ok(());
        }
        if let Some(packet) = packet
            && seconds(packet.pts, input.time_base) >= end
        {
            input.done = true;
            return Ok(());
        }
        let output = &mut self.outputs[input.output];
        for frame in frames(&mut input.decoder, packet)? {
            let first = ((seconds(frame.best_effort_timestamp, input.time_base) - start)
                * f64::from(SAMPLE_RATE))
            .round() as i64;
            let samples = interleaved(&frame, &mut input.resampler)?;
            output.mixer.add(input.slot, first, &samples, input.gain);
        }
        let ready = output.mixer.take(false);
        let index = input.output + 1;
        let writer = &mut self.writer;
        output
            .encoder
            .encode(&ready, &mut |packet| writer.write(index, packet))
    }
}

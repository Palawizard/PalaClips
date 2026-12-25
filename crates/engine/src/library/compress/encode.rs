use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avcodec::{AVCodecContext, AVPacket};
use rsmpeg::avfilter::{AVFilter, AVFilterGraph, AVFilterInOut};
use rsmpeg::avutil::{AVFrame, AVRational, ra};
use rsmpeg::error::RsmpegError;
use rsmpeg::ffi;

use super::super::SAME_IMAGE_SECS;
use super::super::compress_audio::audio_layout;
use super::super::losses::Losses;
use super::super::sounds::{MixedTrack, Part, Sounds};
use super::super::streams::{Stream, Streams};
use super::{CompressPlan, CompressRequest, Job};
use crate::decode::{decoder, ffmpeg_error, frames, open_input, seconds, timestamp};
use crate::encode::{Size, SystemFrameEncoder, pick_encoder_for_file};
use crate::error::{EngineError, Result};
use crate::mux::{Mp4Writer, MuxStream};
use crate::packets::{Packets, late_by, noticed};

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

pub(super) struct Encode {
    packets: Packets,
    writer: Mp4Writer,
    video: usize,
    video_base: AVRational,
    decoder: AVCodecContext,
    chain: VideoChain,
    encoder: SystemFrameEncoder,
    pub(super) sounds: Sounds,
    part: Part,
    threads_lowered: bool,
    source: PathBuf,
    late_start: Option<f64>,
    last_image: Option<f64>,
}

impl Encode {
    pub(super) fn open(job: &Job, plan: &CompressPlan) -> Result<Self> {
        let request = job.request;
        let input = open_input(&request.source)?;
        let streams = Streams::of(&input);
        let video = streams.video()?;
        let decoder = decoder(&video.parameters, video.time_base)?;
        let chosen = pick_encoder_for_file(job.encoders, request.codec.video_codec())?;
        let hdr = job.source.hdr;
        tracing::info!(encoder = %chosen.name, hdr, "compression : encodeur choisi");
        let fps = plan.fps.max(1) as i32;
        let encoder = SystemFrameEncoder::open(
            &chosen.name,
            Size::new(plan.width, plan.height),
            ra(1, fps),
            ra(fps, 1),
            plan.video_kbps,
        )?;
        let format = encoder.pixel_format();
        let chain = VideoChain::open(&decoder, video.time_base, hdr, plan, format)?;
        let sounds = request.sounds(&streams.sounds, plan.audio_kbps)?;
        let written = [&[image_of(&encoder, plan.fps)], sounds.written()].concat();
        let (video, video_base) = (video.index, video.time_base);
        let mut packets = Packets::new(input, video, video_base);
        let late_start = late_by(packets.seek_before(job.start)?, job.start);
        Ok(Self {
            late_start,
            writer: Mp4Writer::create(&job.partial, &written)?,
            packets,
            video,
            video_base,
            decoder,
            chain,
            encoder,
            sounds,
            part: Part {
                begin: job.start,
                end: job.end,
            },
            threads_lowered: false,
            source: request.source.clone(),
            last_image: None,
        })
    }

    pub(super) fn run(
        mut self,
        progress: &mut dyn FnMut(f64),
        cancel: &AtomicBool,
    ) -> Result<Losses> {
        let mut video_done = false;
        while let Some(packet) = self.packets.read()? {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::CompressCancelled);
            }
            if packet.stream_index as usize == self.video {
                if !video_done {
                    video_done = self.video_packet(Some(&packet), progress)?;
                }
            } else {
                self.sounds.packet(packet, self.part, &mut self.writer)?;
            }
            if video_done && self.sounds.are_done() {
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
        self.sounds.finish(self.part.begin, &mut self.writer)?;
        progress(1.0);
        let last_image = self.last_image.ok_or(EngineError::ExportEmpty)?;
        self.writer.finish()?;
        Ok(Losses {
            late_start_secs: self.late_start,
            missing_secs: noticed(self.part.end - last_image),
            late_tracks: self.sounds.late(&self.source, self.part.begin),
        })
    }

    fn video_packet(
        &mut self,
        packet: Option<&AVPacket>,
        progress: &mut dyn FnMut(f64),
    ) -> Result<bool> {
        let Part { begin, end } = self.part;
        let mut finished = false;
        let mut keep = Vec::new();
        for mut frame in frames(&mut self.decoder, packet)? {
            let at = seconds(frame.best_effort_timestamp, self.video_base);
            if at < begin - SAME_IMAGE_SECS {
                continue;
            }
            if at >= end - SAME_IMAGE_SECS {
                finished = true;
                continue;
            }
            progress(((at - begin) / (end - begin)).clamp(0.0, 1.0));
            self.last_image = Some(at);
            frame.set_pts(timestamp((at - begin).max(0.0), self.video_base));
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
}

fn image_of(encoder: &SystemFrameEncoder, fps: u32) -> MuxStream {
    let mut codec_parameters = encoder.codec_parameters();
    // SAFETY: plain field writes on an owned AVCodecParameters copy before the muxer reads it.
    unsafe {
        let raw = &mut *codec_parameters.as_mut_ptr();
        raw.color_primaries = ffi::AVCOL_PRI_BT709;
        raw.color_trc = ffi::AVCOL_TRC_BT709;
        raw.color_space = ffi::AVCOL_SPC_BT709;
        raw.color_range = ffi::AVCOL_RANGE_MPEG;
    }
    MuxStream {
        codec_parameters,
        time_base: ra(1, fps.max(1) as i32),
        frame_rate: Some(fps),
        title: None,
    }
}

impl CompressRequest {
    fn sounds(&self, sounds: &[Stream], kbps: u32) -> Result<Sounds> {
        let layout = audio_layout(sounds.len(), self.all_tracks, self.audio.as_ref());
        let tracks = layout.into_iter().map(|inputs| {
            let named = if inputs.len() == 1 { inputs[0].0 } else { 0 };
            let title = sounds.get(named).and_then(|sound| sound.title.clone());
            MixedTrack { title, inputs }
        });
        Sounds::mixed(sounds, tracks.collect(), kbps)
    }
}

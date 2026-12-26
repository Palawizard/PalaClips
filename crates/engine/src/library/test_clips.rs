use std::ffi::CStr;
use std::path::{Path, PathBuf};

use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVPacket};
use rsmpeg::avutil::{AVDictionary, ra};
use rsmpeg::ffi;

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::config::AudioCodec;
use crate::decode::{decoder, ffmpeg_error, frames, open_input, timestamp};
use crate::encode::{SoundEncoder, plain_image};
use crate::error::Result;
use crate::mux::{Mp4Writer, MuxStream};
use crate::packets::shift_back;

const FPS: i32 = 30;

fn video_packets(source: &Source) -> (MuxStream, Vec<AVPacket>) {
    let (width, height, fps) = (source.width, source.height, source.fps);
    let codec = AVCodec::find_encoder_by_name(source.image_codec).expect("encoder");
    let mut context = AVCodecContext::new(&codec);
    context.set_width(width);
    context.set_height(height);
    context.set_pix_fmt(ffi::AV_PIX_FMT_YUV420P);
    context.set_time_base(ra(1, fps));
    context.set_framerate(ra(fps, 1));
    context.set_gop_size(fps);
    context.set_max_b_frames(source.reordered);
    // A broadcast file has no header of its own: its images carry theirs.
    if source.clock_starts_at_secs == 0.0 {
        context.set_flags(context.flags | ffi::AV_CODEC_FLAG_GLOBAL_HEADER as i32);
    }
    context
        .open(Some(AVDictionary::new_int(
            c"sc_threshold",
            1_000_000_000,
            0,
        )))
        .expect("open");
    let mut packets = Vec::new();
    for index in 0..source.image_seconds.unwrap_or(source.seconds) * fps {
        let luma = ((index % fps) * 8 % 256) as u8;
        let mut frame = plain_image([luma, 128, 128], width, height);
        frame.set_pts(i64::from(index));
        context.send_frame(Some(&frame)).expect("send");
        while let Ok(packet) = context.receive_packet() {
            packets.push(packet);
        }
    }
    context.send_frame(None).expect("flush");
    while let Ok(packet) = context.receive_packet() {
        packets.push(packet);
    }
    let stream = MuxStream {
        codec_parameters: context.extract_codecpar(),
        time_base: context.time_base,
        frame_rate: Some(fps as u32),
        title: None,
    };
    (stream, packets)
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Container {
    Usual,
    Faststart,
    Recorded,
    Unfinished,
}

pub(crate) struct Source {
    pub(crate) seconds: i32,
    pub(crate) image_seconds: Option<i32>,
    pub(crate) level: fn(usize, f64) -> f32,
    pub(crate) sound_secs: fn(usize, i32) -> (f64, f64),
    pub(crate) image_pts: fn(i64) -> i64,
    pub(crate) image_dts: fn(i64) -> i64,
    pub(crate) container: Container,
    pub(crate) codec: AudioCodec,
    pub(crate) image_codec: &'static CStr,
    pub(crate) tracks: usize,
    pub(crate) titles: [&'static str; 3],
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) fps: i32,
    pub(crate) reordered: i32,
    pub(crate) clock_starts_at_secs: f64,
}

impl Source {
    pub(crate) fn lasting(seconds: i32) -> Self {
        Self {
            seconds,
            image_seconds: None,
            level: |_, _| 0.2,
            sound_secs: |_, seconds| (0.0, seconds.into()),
            image_pts: |pts| pts,
            image_dts: |dts| dts,
            container: Container::Usual,
            codec: AudioCodec::Aac,
            image_codec: c"mpeg4",
            tracks: 2,
            titles: ["Mix", "Discord", "Jeu"],
            width: 320,
            height: 180,
            fps: FPS,
            reordered: 0,
            clock_starts_at_secs: 0.0,
        }
    }

    pub(crate) fn write(&self, path: &Path) {
        let (streams, packets) = self.content();
        let mut writer = match self.container {
            Container::Usual => Mp4Writer::create(path, &streams),
            Container::Faststart => Mp4Writer::create_faststart(path, &streams),
            Container::Recorded | Container::Unfinished => {
                Mp4Writer::create_fragmented(path, &streams)
            }
        }
        .expect("writer");
        for (stream, mut packet) in packets {
            let base = streams[stream].time_base;
            shift_back(&mut packet, -timestamp(self.clock_starts_at_secs, base));
            writer.write(stream, packet).expect("write");
        }
        if !matches!(self.container, Container::Unfinished) {
            writer.finish().expect("finish");
        }
    }

    fn content(&self) -> (Vec<MuxStream>, Vec<(usize, AVPacket)>) {
        let (video, video_packets) = video_packets(self);
        let mut streams = vec![video];
        let mut packets: Vec<(f64, usize, AVPacket)> = video_packets
            .into_iter()
            .map(|mut packet| {
                let at = packet.dts as f64 / f64::from(self.fps);
                packet.set_pts((self.image_pts)(packet.pts));
                packet.set_dts((self.image_dts)(packet.dts));
                (at, 0, packet)
            })
            .collect();
        let titles = self.titles.into_iter().take(self.tracks);
        for (track, title) in titles.enumerate() {
            let (from, to) = (self.sound_secs)(track, self.seconds);
            let [from, to] = [from, to].map(|secs| (secs * f64::from(SAMPLE_RATE)) as i64);
            let samples: Vec<f32> = (from..to)
                .map(|frame| (self.level)(track, frame as f64 / f64::from(SAMPLE_RATE)))
                .flat_map(|level| [level; CHANNELS])
                .collect();
            let mut encoder =
                SoundEncoder::open(self.codec, SAMPLE_RATE, CHANNELS, 192).expect("encoder");
            for chunk in samples.chunks(960) {
                encoder
                    .encode(chunk, &mut |mut packet| {
                        shift_back(&mut packet, -from);
                        let at = packet.pts as f64 / f64::from(SAMPLE_RATE);
                        packets.push((at, track + 1, packet));
                        Ok(())
                    })
                    .expect("encode");
            }
            streams.push(MuxStream {
                codec_parameters: encoder.codec_parameters(),
                time_base: encoder.time_base(),
                frame_rate: None,
                title: Some(title.into()),
            });
        }
        packets.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let packets = packets.into_iter();
        (
            streams,
            packets
                .map(|(_, stream, packet)| (stream, packet))
                .collect(),
        )
    }
}

pub(crate) fn write_source(path: &Path, seconds: i32) {
    Source::lasting(seconds).write(path);
}

pub(crate) fn first_luma(path: &Path) -> Result<u8> {
    let mut input = open_input(path)?;
    let stream = &input.streams()[0];
    let mut decoder = decoder(&stream.codecpar(), stream.time_base)?;
    loop {
        let packet = input.read_packet().map_err(ffmpeg_error)?;
        if packet
            .as_ref()
            .is_some_and(|packet| packet.stream_index != 0)
        {
            continue;
        }
        if let Some(frame) = frames(&mut decoder, packet.as_ref())?.first() {
            // SAFETY: a decoded planar image has at least one byte in its first plane.
            return Ok(unsafe { *frame.data[0] });
        }
        assert!(packet.is_some(), "no image");
    }
}

pub(crate) fn image_count(path: &Path) -> Result<usize> {
    let mut input = open_input(path)?;
    let mut count = 0;
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        count += usize::from(packet.stream_index == 0);
    }
    Ok(count)
}

pub(crate) fn scratch_dir(group: &str, name: &str) -> PathBuf {
    std::env::temp_dir()
        .join(format!("palaclips-{group}-tests"))
        .join(format!("{name}-{}", std::process::id()))
}

pub(crate) fn scratch(group: &str, name: &str) -> PathBuf {
    let dir = scratch_dir(group, name);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

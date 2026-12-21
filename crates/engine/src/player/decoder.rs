use std::ffi::c_int;

use rsmpeg::avcodec::{AVCodecContext, AVPacket};
use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use super::images::AHEAD;
use super::reader::VideoStream;
use super::state::playback_error;
use crate::decode::{Readable, ffmpeg_error, readable_frames, seconds, unopened_decoder};
use crate::encode::hw_device_context;
use crate::error::{EngineError, Result};

const SOFTWARE_THREADS: usize = 8;
const KEPT_IMAGES: c_int = AHEAD as c_int + 4;

pub struct VideoDecoder {
    stream: VideoStream,
    context: AVCodecContext,
    hardware: bool,
    decoded: bool,
    unanswered: Vec<AVPacket>,
}

impl std::fmt::Debug for VideoDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoDecoder")
            .field("hardware", &self.hardware)
            .finish_non_exhaustive()
    }
}

impl VideoDecoder {
    pub fn open(stream: &VideoStream, device: Option<&ID3D11Device>) -> Result<Self> {
        let context = match device.map(|device| hardware_context(stream, device)) {
            Some(Ok(context)) => Some(context),
            Some(Err(error)) => {
                let error = playback_error(error);
                tracing::warn!(%error, "décodage par la carte graphique indisponible");
                None
            }
            None => None,
        };
        let hardware = context.is_some();
        Ok(Self {
            stream: stream.clone(),
            context: match context {
                Some(context) => context,
                None => software_context(stream)?,
            },
            hardware,
            decoded: false,
            unanswered: Vec::new(),
        })
    }

    pub fn decode(&mut self, packet: Option<&AVPacket>) -> Result<Readable> {
        let on_trial = self.hardware && !self.decoded;
        if let Some(packet) = packet.filter(|_| on_trial) {
            self.unanswered.push(shared_copy(packet)?);
        }
        let mut readable = readable_frames(&mut self.context, packet);
        if on_trial
            && readable.frames.is_empty()
            && let Some(error) = readable.error.take().map(playback_error)
        {
            tracing::warn!(%error, "aucune image par la carte graphique, décodage par le processeur");
            readable = self.start_again_on_the_processor(packet.is_none())?;
        }
        if !readable.frames.is_empty() {
            self.decoded = true;
            self.unanswered = Vec::new();
        }
        Ok(readable)
    }

    fn start_again_on_the_processor(&mut self, ended: bool) -> Result<Readable> {
        self.context = software_context(&self.stream)?;
        self.hardware = false;
        let packets = std::mem::take(&mut self.unanswered);
        let mut all = Readable::default();
        for packet in packets.iter().map(Some).chain(ended.then_some(None)) {
            let readable = readable_frames(&mut self.context, packet);
            all.frames.extend(readable.frames);
            all.error = all.error.or(readable.error);
        }
        Ok(all)
    }

    pub fn flush(&mut self) {
        self.context.flush_buffers();
        self.unanswered.clear();
    }

    pub fn sent_at(&self, packet: &AVPacket) -> Option<f64> {
        (packet.pts != ffi::AV_NOPTS_VALUE).then(|| seconds(packet.pts, self.stream.time_base))
    }

    pub fn decoded_at(&self, packet: &AVPacket) -> Option<f64> {
        (packet.dts != ffi::AV_NOPTS_VALUE).then(|| seconds(packet.dts, self.stream.time_base))
    }

    pub fn at(&self, frame: &AVFrame) -> f64 {
        seconds(frame.best_effort_timestamp, self.stream.time_base)
    }
}

fn shared_copy(packet: &AVPacket) -> Result<AVPacket> {
    let mut copy = AVPacket::new();
    // SAFETY: both packets are valid, and the copy only adds a reference to the same content.
    let referenced = unsafe { ffi::av_packet_ref(copy.as_mut_ptr(), packet.as_ptr()) };
    if referenced < 0 {
        return Err(EngineError::Read("mémoire insuffisante".into()));
    }
    Ok(copy)
}

unsafe extern "C" fn only_d3d11(
    _context: *mut ffi::AVCodecContext,
    formats: *const ffi::AVPixelFormat,
) -> ffi::AVPixelFormat {
    let mut next = formats;
    // SAFETY: FFmpeg passes a list that ends with AV_PIX_FMT_NONE.
    unsafe {
        while *next != ffi::AV_PIX_FMT_NONE && *next != ffi::AV_PIX_FMT_D3D11 {
            next = next.add(1);
        }
        *next
    }
}

fn hardware_context(stream: &VideoStream, device: &ID3D11Device) -> Result<AVCodecContext> {
    let native = (stream.parameters.codec_id == ffi::AV_CODEC_ID_AV1).then_some(c"av1");
    let mut context = unopened_decoder(&stream.parameters, stream.time_base, native)?;
    context.set_hw_device_ctx(hw_device_context(device)?);
    context.set_get_format(Some(only_d3d11));
    // SAFETY: the context is not open yet, its pool of surfaces may still be enlarged.
    unsafe { (*context.as_mut_ptr()).extra_hw_frames = KEPT_IMAGES };
    context.open(None).map_err(ffmpeg_error)?;
    Ok(context)
}

fn software_context(stream: &VideoStream) -> Result<AVCodecContext> {
    let mut context = unopened_decoder(&stream.parameters, stream.time_base, None)?;
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(SOFTWARE_THREADS);
    // SAFETY: the context is not open yet, its thread count may still be set.
    unsafe { (*context.as_mut_ptr()).thread_count = threads as c_int };
    context.open(None).map_err(ffmpeg_error)?;
    Ok(context)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::ffi::CStr;

    use rsmpeg::avcodec::AVCodec;
    use rsmpeg::avutil::ra;

    use super::*;
    use crate::encode::{frame_texture, plain_image};
    use crate::player::backlog::Backlog;

    const IMAGES: i64 = 30;

    fn encoded(encoder: &CStr) -> (VideoStream, Vec<AVPacket>) {
        let codec = AVCodec::find_encoder_by_name(encoder).expect("encoder");
        let mut context = AVCodecContext::new(&codec);
        context.set_width(320);
        context.set_height(192);
        context.set_pix_fmt(ffi::AV_PIX_FMT_YUV420P);
        context.set_time_base(ra(1, 30));
        context.set_framerate(ra(30, 1));
        context.set_gop_size(15);
        context.set_flags(context.flags | ffi::AV_CODEC_FLAG_GLOBAL_HEADER as i32);
        context.open(None).expect("open");
        let mut packets = Vec::new();
        for index in 0..=IMAGES {
            let mut frame = plain_image([index as u8 * 8, 128, 128], 320, 192);
            frame.set_pts(index);
            context
                .send_frame((index < IMAGES).then_some(&frame))
                .expect("send");
            while let Ok(packet) = context.receive_packet() {
                packets.push(packet);
            }
        }
        let stream = VideoStream {
            parameters: context.extract_codecpar(),
            time_base: context.time_base,
        };
        (stream, packets)
    }

    fn instants(decoder: &mut VideoDecoder, packets: &[AVPacket]) -> Vec<i64> {
        packets
            .iter()
            .map(Some)
            .chain([None])
            .flat_map(|packet| decoder.decode(packet).expect("decode").frames)
            .map(|frame| frame.best_effort_timestamp)
            .collect()
    }

    #[test]
    fn every_codec_of_a_clip_is_decoded_by_the_processor_in_order() {
        crate::encode::route_ffmpeg_logs();
        for encoder in [c"libopenh264", c"libkvazaar", c"libsvtav1"] {
            let (stream, packets) = encoded(encoder);
            let mut decoder = VideoDecoder::open(&stream, None).expect("decoder");
            assert_eq!(
                instants(&mut decoder, &packets),
                (0..IMAGES).collect::<Vec<_>>(),
                "{encoder:?}"
            );
        }
    }

    fn unreadable(packet: &AVPacket) -> AVPacket {
        let mut damaged = AVPacket::new();
        // SAFETY: the packet is fresh, and exactly the 64 allocated bytes are written.
        unsafe {
            assert_eq!(ffi::av_new_packet(damaged.as_mut_ptr(), 64), 0);
            damaged.data.write_bytes(0, 64);
        }
        damaged.set_pts(packet.pts);
        damaged.set_dts(packet.dts);
        damaged
    }

    #[test]
    fn a_damaged_image_near_the_end_does_not_hide_the_last_ones() {
        let (stream, mut packets) = encoded(c"mpeg4");
        packets[27] = unreadable(&packets[27]);
        let mut decoder = VideoDecoder::open(&stream, None).expect("decoder");
        let seen = instants(&mut decoder, &packets);
        assert_eq!(seen[..27], (0..27).collect::<Vec<_>>());
        assert_eq!(seen[27..], [28, 29]);
    }

    #[test]
    fn a_damaged_packet_of_a_clip_loses_only_the_images_that_need_it() {
        for (encoder, lost, reported) in [
            (c"libopenh264", 7..=7, true),
            (c"libkvazaar", 5..=7, true),
            (c"libsvtav1", 7..=7, false),
        ] {
            let (stream, mut packets) = encoded(encoder);
            packets[7] = unreadable(&packets[7]);
            let mut decoder = VideoDecoder::open(&stream, None).expect("decoder");
            let mut seen = Vec::new();
            let mut errors = 0;
            for packet in packets.iter().map(Some).chain([None]) {
                let readable = decoder.decode(packet).expect("decode");
                errors += usize::from(readable.error.is_some());
                seen.extend(readable.frames.iter().map(|f| f.best_effort_timestamp));
            }
            let expected: Vec<_> = (0..IMAGES).filter(|at| !lost.contains(at)).collect();
            assert_eq!(seen, expected, "{encoder:?}");
            assert_eq!(errors, usize::from(reported), "{encoder:?}");
        }
    }

    #[test]
    fn leaving_the_card_for_a_damaged_image_loses_no_readable_one() {
        let (stream, mut packets) = encoded(c"mpeg4");
        packets.insert(0, unreadable(&packets[0]));
        let mut decoder = VideoDecoder::open(&stream, None).expect("decoder");
        decoder.hardware = true;
        let seen = instants(&mut decoder, &packets);
        assert!(!decoder.hardware);
        assert_eq!(seen, (0..IMAGES).collect::<Vec<_>>());
    }

    #[test]
    fn a_damaged_image_after_the_first_ones_does_not_give_up_the_card() {
        let (stream, mut packets) = encoded(c"mpeg4");
        packets[20] = unreadable(&packets[20]);
        let mut decoder = VideoDecoder::open(&stream, None).expect("decoder");
        decoder.hardware = true;
        let seen = instants(&mut decoder, &packets);
        assert!(seen.len() >= 20, "{seen:?}");
        assert!(decoder.hardware);
        assert!(decoder.unanswered.is_empty());
    }

    #[test]
    fn packets_sent_before_a_seek_are_never_sent_again() {
        let (stream, packets) = encoded(c"mpeg4");
        let mut decoder = VideoDecoder::open(&stream, None).expect("decoder");
        decoder.hardware = true;
        decoder
            .unanswered
            .push(shared_copy(&packets[0]).expect("copy"));
        decoder.flush();
        assert!(decoder.unanswered.is_empty());
    }

    #[test]
    #[ignore = "needs a graphics card with a video decoder"]
    fn the_graphics_card_decodes_every_codec_of_a_clip_in_order() {
        let device = crate::encode::create_playback_device().expect("device");
        let mut backlog = Backlog::new(&device).expect("backlog");
        for encoder in [c"libopenh264", c"libkvazaar", c"libsvtav1"] {
            let (stream, packets) = encoded(encoder);
            let mut decoder = VideoDecoder::open(&stream, Some(&device)).expect("decoder");
            let mut kept = VecDeque::new();
            for packet in &packets[..20] {
                kept.extend(decoder.decode(Some(packet)).expect("decode").frames);
                kept.drain(..kept.len().saturating_sub(AHEAD + 1));
            }
            decoder.flush();
            let mut seen = Vec::new();
            for packet in packets.iter().map(Some).chain([None]) {
                for frame in decoder.decode(packet).expect("decode").frames {
                    assert_eq!(frame.format, ffi::AV_PIX_FMT_D3D11, "{encoder:?}");
                    let (texture, slice) = frame_texture(&frame).expect("texture");
                    backlog.hold(texture, slice).expect("hold");
                    seen.push(frame.best_effort_timestamp);
                    kept.push_back(frame);
                }
                kept.drain(..kept.len().saturating_sub(AHEAD + 1));
            }
            assert!(decoder.hardware, "{encoder:?}");
            assert_eq!(seen, (0..IMAGES).collect::<Vec<_>>(), "{encoder:?}");
        }
    }

    #[test]
    fn decoding_starts_again_from_the_first_image_after_a_flush() {
        let (stream, packets) = encoded(c"libopenh264");
        let mut decoder = VideoDecoder::open(&stream, None).expect("decoder");
        for packet in &packets[..20] {
            decoder.decode(Some(packet)).expect("decode");
        }
        decoder.flush();
        assert_eq!(
            instants(&mut decoder, &packets),
            (0..IMAGES).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_card_that_cannot_decode_leaves_every_image_to_the_processor() {
        let device = crate::encode::warp_device();
        for encoder in [c"libopenh264", c"libkvazaar", c"libsvtav1"] {
            let (stream, packets) = encoded(encoder);
            let mut decoder = VideoDecoder::open(&stream, Some(&device)).expect("decoder");
            assert_eq!(
                instants(&mut decoder, &packets),
                (0..IMAGES).collect::<Vec<_>>(),
                "{encoder:?}"
            );
        }
    }
}

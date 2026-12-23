use std::path::Path;
use std::ptr::{NonNull, null_mut};

use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters, AVPacket};
use rsmpeg::avutil::{AVFrame, ra};
use rsmpeg::ffi;
use rsmpeg::swscale::SwsContext;

use super::d3d11::ffmpeg_error;
use crate::decode::{decoder, frames};
use crate::error::{EngineError, Result};
use crate::replay::packet_data;

pub const THUMBNAIL_WIDTH: i32 = 480;

pub fn write_thumbnail(
    codec_parameters: &AVCodecParameters,
    keyframe: &AVPacket,
    path: &Path,
) -> Result<()> {
    let picture = decode(codec_parameters, keyframe)?;
    let jpeg = encode_jpeg(&picture, THUMBNAIL_WIDTH)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, jpeg)?;
    Ok(())
}

pub fn encode_jpeg(picture: &AVFrame, width: i32) -> Result<Vec<u8>> {
    let height = (picture.height as i64 * width as i64 / picture.width.max(1) as i64) as i32 & !1;
    let mut scaled = AVFrame::new();
    scaled.set_width(width);
    scaled.set_height(height);
    scaled.set_format(ffi::AV_PIX_FMT_YUV420P);
    scaled.alloc_buffer().map_err(ffmpeg_error)?;
    full_range_scaler(picture, width, height)?
        .scale_frame(picture, 0, picture.height, &mut scaled)
        .map_err(ffmpeg_error)?;

    let codec = AVCodec::find_encoder(ffi::AV_CODEC_ID_MJPEG)
        .ok_or_else(|| EngineError::Encoder("encodeur JPEG absent de FFmpeg".into()))?;
    let mut encoder = AVCodecContext::new(&codec);
    encoder.set_width(width);
    encoder.set_height(height);
    encoder.set_pix_fmt(ffi::AV_PIX_FMT_YUV420P);
    encoder.set_time_base(ra(1, 1));
    // SAFETY: the context is valid and not opened yet.
    unsafe { (*encoder.as_mut_ptr()).color_range = ffi::AVCOL_RANGE_JPEG };
    encoder.open(None).map_err(ffmpeg_error)?;
    encoder.send_frame(Some(&scaled)).map_err(ffmpeg_error)?;
    encoder.send_frame(None).map_err(ffmpeg_error)?;
    let jpeg = encoder.receive_packet().map_err(ffmpeg_error)?;
    Ok(packet_data(&jpeg).to_vec())
}

// The ranges are set before the start: FFmpeg only copies an image of the same size when they match.
fn full_range_scaler(picture: &AVFrame, width: i32, height: i32) -> Result<SwsContext> {
    let refused = || EngineError::Encoder("mise à l'échelle de la miniature impossible".into());
    let (format, full_range) = format_and_range(picture.format);
    // SAFETY: the allocated context is owned by `scaler`, which frees it.
    let mut scaler = unsafe {
        SwsContext::from_raw(NonNull::new(ffi::sws_alloc_context()).ok_or_else(refused)?)
    };
    // SAFETY: the context is valid and not started yet; no filter is given.
    let status = unsafe {
        let raw = &mut *scaler.as_mut_ptr();
        (raw.src_w, raw.src_h, raw.src_format) = (picture.width, picture.height, format);
        (raw.dst_w, raw.dst_h, raw.dst_format) = (width, height, ffi::AV_PIX_FMT_YUV420P);
        (raw.src_range, raw.dst_range) = (i32::from(full_range), 1);
        raw.flags = ffi::SWS_BILINEAR as u32;
        ffi::sws_init_context(raw, null_mut(), null_mut())
    };
    if status < 0 {
        return Err(refused());
    }
    Ok(scaler)
}

// The deprecated "J" formats only say that the colours use the full range.
fn format_and_range(format: ffi::AVPixelFormat) -> (ffi::AVPixelFormat, bool) {
    match format {
        ffi::AV_PIX_FMT_YUVJ420P => (ffi::AV_PIX_FMT_YUV420P, true),
        ffi::AV_PIX_FMT_YUVJ422P => (ffi::AV_PIX_FMT_YUV422P, true),
        ffi::AV_PIX_FMT_YUVJ444P => (ffi::AV_PIX_FMT_YUV444P, true),
        other => (other, false),
    }
}

fn decode(codec_parameters: &AVCodecParameters, keyframe: &AVPacket) -> Result<AVFrame> {
    let mut decoder = decoder(codec_parameters, ra(1, 1))?;
    let mut images = frames(&mut decoder, Some(keyframe))?;
    images.append(&mut frames(&mut decoder, None)?);
    images
        .into_iter()
        .next()
        .ok_or(EngineError::ClipDamaged("image clé illisible"))
}

pub fn encode_png_rgba(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let row = width as usize * 4;
    if pixels.len() != row * height as usize {
        return Err(EngineError::Encoder(
            "image RGBA de taille inattendue".into(),
        ));
    }
    let mut picture = AVFrame::new();
    picture.set_width(width as i32);
    picture.set_height(height as i32);
    picture.set_format(ffi::AV_PIX_FMT_RGBA);
    picture.alloc_buffer().map_err(ffmpeg_error)?;
    let stride = picture.linesize[0] as usize;
    for (index, source) in pixels.chunks_exact(row).enumerate() {
        // SAFETY: the frame was allocated for `height` rows of at least `row` bytes each.
        unsafe {
            std::ptr::copy_nonoverlapping(
                source.as_ptr(),
                picture.data[0].add(index * stride),
                row,
            );
        }
    }
    let codec = AVCodec::find_encoder(ffi::AV_CODEC_ID_PNG)
        .ok_or_else(|| EngineError::Encoder("encodeur PNG absent de FFmpeg".into()))?;
    let mut encoder = AVCodecContext::new(&codec);
    encoder.set_width(width as i32);
    encoder.set_height(height as i32);
    encoder.set_pix_fmt(ffi::AV_PIX_FMT_RGBA);
    encoder.set_time_base(ra(1, 1));
    encoder.open(None).map_err(ffmpeg_error)?;
    encoder.send_frame(Some(&picture)).map_err(ffmpeg_error)?;
    encoder.send_frame(None).map_err(ffmpeg_error)?;
    let png = encoder.receive_packet().map_err(ffmpeg_error)?;
    Ok(packet_data(&png).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::{plain_image, route_ffmpeg_logs};
    use crate::test_log::logged;

    fn centre(jpeg: &[u8]) -> [u8; 3] {
        let codec = AVCodec::find_decoder(ffi::AV_CODEC_ID_MJPEG).expect("decoder");
        let mut decoder = AVCodecContext::new(&codec);
        decoder.open(None).expect("open");
        let mut packet = AVPacket::new();
        // SAFETY: the packet is fresh, and exactly the allocated bytes are written.
        unsafe {
            let size = jpeg.len();
            assert_eq!(ffi::av_new_packet(packet.as_mut_ptr(), size as i32), 0);
            std::ptr::copy_nonoverlapping(jpeg.as_ptr(), packet.data, size);
        }
        let image = frames(&mut decoder, Some(&packet))
            .expect("image")
            .remove(0);
        [0, 1, 2].map(|plane| {
            let half = if plane == 0 { 2 } else { 4 };
            let offset = image.height / half * image.linesize[plane] + image.width / half;
            // SAFETY: the middle of the plane lies inside the decoded image.
            unsafe { *image.data[plane].add(offset as usize) }
        })
    }

    #[test]
    fn a_picture_keeps_its_colours_without_a_line_in_the_log() {
        route_ffmpeg_logs();
        let limited = plain_image([63, 102, 240], 128, 72);
        let mut full = plain_image([55, 98, 255], 128, 72);
        full.set_format(ffi::AV_PIX_FMT_YUVJ420P);
        for picture in [limited, full] {
            for width in [64, picture.width] {
                let mut jpeg = Vec::new();
                let lines = logged(|| jpeg = encode_jpeg(&picture, width).expect("jpeg"));
                assert!(lines.is_empty(), "{lines:?}");
                let colour = centre(&jpeg);
                let red = [55u8, 98, 255];
                let near = colour
                    .iter()
                    .zip(red)
                    .all(|(got, red)| got.abs_diff(red) <= 1);
                assert!(near, "{width}: {colour:?}");
            }
        }
    }

    #[test]
    fn a_packet_that_gives_no_image_is_refused_and_writes_no_file() {
        let dir = crate::library::scratch("thumbnail", "no-image");
        let clip = dir.join("source.mp4");
        let source = crate::library::Source {
            reordered: 2,
            ..crate::library::Source::lasting(1)
        };
        source.write(&clip);
        let mut input = crate::decode::open_input(&clip).expect("input");
        let parameters = input.streams()[0].codecpar().clone();
        let mut shown_before = i64::MIN;
        let between = loop {
            let packet = input.read_packet().expect("read").expect("packet");
            if packet.stream_index != 0 {
                continue;
            }
            if packet.pts < shown_before {
                break packet;
            }
            shown_before = packet.pts;
        };
        let thumbnail = dir.join("thumbnails").join("source.jpg");
        let refused = write_thumbnail(&parameters, &between, &thumbnail);
        assert!(
            matches!(refused, Err(EngineError::ClipDamaged(_))),
            "{refused:?}"
        );
        assert!(!thumbnail.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn png_encoder_writes_a_png_signature() {
        let pixels = [255u8, 0, 0, 128].repeat(4 * 4);
        let png = encode_png_rgba(&pixels, 4, 4).expect("png");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn png_encoder_refuses_a_wrong_buffer_size() {
        assert!(encode_png_rgba(&[0; 12], 4, 4).is_err());
    }
}

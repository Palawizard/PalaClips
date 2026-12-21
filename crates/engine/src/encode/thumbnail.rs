use std::path::Path;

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
    scaled.set_format(ffi::AV_PIX_FMT_YUVJ420P);
    scaled.alloc_buffer().map_err(ffmpeg_error)?;
    let mut scaler = SwsContext::get_context(
        picture.width,
        picture.height,
        picture.format,
        width,
        height,
        ffi::AV_PIX_FMT_YUVJ420P,
        ffi::SWS_BILINEAR,
        None,
        None,
        None,
    )
    .ok_or_else(|| EngineError::Encoder("mise à l'échelle de la miniature impossible".into()))?;
    scaler
        .scale_frame(picture, 0, picture.height, &mut scaled)
        .map_err(ffmpeg_error)?;

    let codec = AVCodec::find_encoder(ffi::AV_CODEC_ID_MJPEG)
        .ok_or_else(|| EngineError::Encoder("encodeur JPEG absent de FFmpeg".into()))?;
    let mut encoder = AVCodecContext::new(&codec);
    encoder.set_width(width);
    encoder.set_height(height);
    encoder.set_pix_fmt(ffi::AV_PIX_FMT_YUVJ420P);
    encoder.set_time_base(ra(1, 1));
    encoder.open(None).map_err(ffmpeg_error)?;
    encoder.send_frame(Some(&scaled)).map_err(ffmpeg_error)?;
    encoder.send_frame(None).map_err(ffmpeg_error)?;
    let jpeg = encoder.receive_packet().map_err(ffmpeg_error)?;
    Ok(packet_data(&jpeg).to_vec())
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

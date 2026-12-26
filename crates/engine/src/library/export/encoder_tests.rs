use super::*;
use crate::config::{EncoderChoice, VideoCodec};
use crate::encode::{pick_encoder, video_encoders};
use crate::library::{first_luma, image_count, probe_clip};
use crate::mux::MuxStream;

const FIRST_KEPT: i64 = 45;

struct Cut {
    duration: f64,
    first_luma: u8,
    images: usize,
    exported: Losses,
}

fn svt() -> [EncoderInfo; 1] {
    [EncoderInfo {
        adapter: None,
        name: "libsvtav1".into(),
        description: String::new(),
        codec: VideoCodec::Av1,
        hardware: false,
        failure: None,
    }]
}

fn precise_cut(
    encoders: &[EncoderInfo],
    codec: VideoCodec,
    name: &str,
    (start_secs, end_secs): (f64, f64),
) -> Result<Cut> {
    let dir = std::env::temp_dir()
        .join("palaclips-export-tests")
        .join(format!("precise-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir)?;
    let encoder = pick_encoder(encoders, codec, EncoderChoice::Auto)?;
    let base = rsmpeg::avutil::ra(1, 30);
    let size = Size::new(320, 180);
    let mut source_encoder =
        SystemFrameEncoder::open(&encoder.name, size, base, rsmpeg::avutil::ra(30, 1), 2_000)?;
    let stream = MuxStream {
        codec_parameters: source_encoder.codec_parameters(),
        time_base: base,
        frame_rate: Some(30),
        title: None,
    };
    let source = dir.join("source.mp4");
    let mut writer = Mp4Writer::create(&source, std::slice::from_ref(&stream))?;
    for index in 0..150 {
        let mut frame = AVFrame::new();
        frame.set_width(320);
        frame.set_height(180);
        frame.set_format(source_encoder.pixel_format());
        frame.alloc_buffer().map_err(ffmpeg_error)?;
        let luma = if index == FIRST_KEPT { 200 } else { 40 };
        // SAFETY: the first plane holds 180 lines of `linesize` bytes.
        unsafe { frame.data[0].write_bytes(luma, 180 * frame.linesize[0] as usize) };
        frame.set_pts(index);
        source_encoder.encode(Some(&frame), &mut |packet| writer.write(0, packet))?;
    }
    source_encoder.encode(None, &mut |packet| writer.write(0, packet))?;
    writer.finish()?;
    let request = ExportRequest {
        source,
        output: dir.join("cut.mp4"),
        start_secs,
        end_secs,
        precise: true,
        tracks: Vec::new(),
        gains: Vec::new(),
        mix: false,
        mix_title: String::new(),
        mix_kbps: 192,
    };
    let exported = export_clip(&request, encoders, &mut |_| {}, &AtomicBool::new(false));
    let cut = exported.and_then(|exported| {
        Ok(Cut {
            duration: probe_clip(&request.output)?.duration_secs,
            first_luma: first_luma(&request.output)?,
            images: image_count(&request.output)?,
            exported,
        })
    });
    let left = request.output.exists() || partial_path(&request.output).exists();
    std::fs::remove_dir_all(&dir).ok();
    assert!(cut.is_ok() || !left, "a refused cut left a file");
    cut
}

fn starts_on_the_exact_frame(cut: &Cut) {
    assert!((cut.duration - 1.5).abs() < 0.07, "{}", cut.duration);
    assert!(cut.first_luma > 150, "{}", cut.first_luma);
    assert_eq!(cut.exported, Losses::default());
}

#[test]
#[ignore = "needs a hardware video encoder"]
fn a_precise_cut_starts_on_the_exact_frame() -> Result<()> {
    let cut = precise_cut(&video_encoders()?, VideoCodec::H264, "h264", (1.5, 3.0))?;
    starts_on_the_exact_frame(&cut);
    Ok(())
}

#[test]
fn a_precise_cut_on_the_processor_starts_on_the_exact_frame() -> Result<()> {
    let cut = precise_cut(&svt(), VideoCodec::Av1, "av1", (1.5, 3.0))?;
    starts_on_the_exact_frame(&cut);
    Ok(())
}

#[test]
fn a_precise_cut_keeps_the_image_that_a_rounded_time_points_at() -> Result<()> {
    let cut = precise_cut(&svt(), VideoCodec::Av1, "rounded", (1.500_3, 3.000_3))?;
    starts_on_the_exact_frame(&cut);
    assert_eq!(cut.images, 45, "and not one more");
    Ok(())
}

#[test]
fn a_precise_cut_keeps_the_last_images_of_the_clip_and_tells_it_is_shorter() -> Result<()> {
    let cut = precise_cut(&svt(), VideoCodec::Av1, "last", (1.5, 6.0))?;
    assert!((cut.duration - 3.5).abs() < 0.05, "{}", cut.duration);
    let missing = cut.exported.missing_secs.expect("told shorter");
    assert!((missing - 1.0).abs() < 0.1, "{missing}");
    Ok(())
}

#[test]
fn a_precise_cut_past_the_last_image_is_refused() {
    let refused = precise_cut(&svt(), VideoCodec::Av1, "past", (8.0, 9.0));
    assert!(matches!(refused, Err(EngineError::ExportEmpty)));
}

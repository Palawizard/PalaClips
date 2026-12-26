use anyhow::Result;
use palaclips_engine::config::{EncoderChoice, VideoCodec};

pub fn try_output(
    codec: VideoCodec,
    choice: EncoderChoice,
    width: u32,
    height: u32,
    fps: u32,
    skip_limit: bool,
) -> Result<()> {
    use palaclips_engine::encode::{Size, probe_output, try_output, video_encoders};

    let encoders = video_encoders()?;
    let size = Size::new(width, height);
    let outcome = if skip_limit {
        probe_output(&encoders, codec, choice, size, fps)
    } else {
        try_output(&encoders, codec, choice, size, fps)
    };
    match outcome {
        Ok(()) => println!("{codec:?} {width}x{height} {fps} i/s : accepté"),
        Err(error) => println!("{codec:?} {width}x{height} {fps} i/s : {error}"),
    }
    Ok(())
}

pub fn ffmpeg_info() -> Result<()> {
    use palaclips_engine::encode::{ffmpeg_version, video_encoders};

    println!("FFmpeg {}", ffmpeg_version());
    let encoders = video_encoders()?;
    for encoder in &encoders {
        let kind = if encoder.hardware { "matériel" } else { "CPU" };
        match &encoder.failure {
            None => println!(
                "  {:<14} {kind:<9} disponible     {}",
                encoder.name, encoder.description
            ),
            Some(reason) => println!("  {:<14} {kind:<9} indisponible   {reason}", encoder.name),
        }
    }
    if !encoders.iter().any(|encoder| encoder.is_available()) {
        anyhow::bail!(palaclips_engine::EngineError::NoVideoEncoder);
    }
    Ok(())
}

pub fn probe_encoder_threads(
    encoder: &str,
    width: u32,
    height: u32,
    fps: u32,
    frames: i64,
) -> Result<()> {
    use palaclips_engine::encode::{
        Size, VideoEncoder, VideoEncoderSettings, create_device, threads,
    };

    let device = create_device()?;
    let mut known = threads::thread_ids();
    let mut report = |stage: &str| {
        let now = threads::thread_ids();
        let created: Vec<u32> = now.difference(&known).copied().collect();
        println!(
            "{stage} : {} fils de plus ({} au total)",
            created.len(),
            now.len()
        );
        for info in created.into_iter().filter_map(threads::thread_info) {
            println!(
                "  fil {:>6}  priorité {:>3}  départ {}",
                info.id,
                info.priority,
                info.module.as_deref().unwrap_or("?")
            );
        }
        known = now;
    };
    let mut encoder = VideoEncoder::open(
        &device,
        &VideoEncoderSettings {
            encoder: encoder.to_owned(),
            size: Size::new(width, height),
            fps,
            bitrate_kbps: 10_000,
            keyframe_interval_secs: 1.0,
        },
    )?;
    report("ouverture");
    let mut packets = 0;
    let mut count = |_| {
        packets += 1;
        Ok(())
    };
    for pts in 0..frames {
        let frame = encoder.acquire_frame()?;
        encoder.encode(frame, pts, &mut count)?;
        if pts == 0 {
            report("1re image");
        }
    }
    report(&format!("{frames} images"));
    encoder.finish(&mut count)?;
    report("fin");
    drop(encoder);
    report("encodeur fermé");
    println!("{packets} paquets");
    Ok(())
}

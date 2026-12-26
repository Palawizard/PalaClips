use super::*;
use crate::library::{FREE_BYTES, STOP_FREE_BYTES, first_luma};

fn source(width: u32, height: u32, fps: f64, seconds: f64, megabytes: u64) -> SourceInfo {
    SourceInfo {
        duration_secs: seconds,
        width,
        height,
        fps,
        hdr: false,
        audio_tracks: vec!["Mix complet".into(), "Micro".into(), "Discord".into()],
        size_bytes: megabytes * 1_000_000,
    }
}

#[test]
fn the_plan_fits_the_target_with_its_margin() -> Result<()> {
    let clip = source(2560, 1440, 60.0, 60.0, 300);
    let plan = plan(&clip, 20_000_000, CompressCodec::H264, false, None, 60.0)?;
    assert_eq!(plan.audio_tracks, 1);
    assert!(plan.estimated_bytes(60.0) <= 20_000_000, "{plan:?}");
    assert!(plan.estimated_bytes(60.0) >= 19_000_000, "{plan:?}");
    Ok(())
}

#[test]
fn a_tight_target_lowers_resolution_then_frame_rate() -> Result<()> {
    let clip = source(2560, 1440, 60.0, 60.0, 300);
    let generous = plan(&clip, 500_000_000, CompressCodec::H264, false, None, 60.0)?;
    assert_eq!((generous.height, generous.fps), (1440, 60));
    let discord = plan(&clip, 20_000_000, CompressCodec::H264, false, None, 60.0)?;
    assert_eq!(discord.height, 720, "{discord:?}");
    let long = plan(&clip, 20_000_000, CompressCodec::H264, false, None, 300.0)?;
    assert!(long.fps == 30 && long.height <= 720, "{long:?}");
    let tiny = plan(&clip, 20_000_000, CompressCodec::H264, false, None, 900.0)?;
    assert_eq!((tiny.height, tiny.fps), (480, 30), "{tiny:?}");
    Ok(())
}

#[test]
fn av1_keeps_more_pixels_for_the_same_size() -> Result<()> {
    let clip = source(2560, 1440, 60.0, 60.0, 300);
    let h264 = plan(&clip, 50_000_000, CompressCodec::H264, false, None, 60.0)?;
    let av1 = plan(&clip, 50_000_000, CompressCodec::Av1, false, None, 60.0)?;
    assert!(
        av1.height * av1.fps >= h264.height * h264.fps,
        "{h264:?} {av1:?}"
    );
    Ok(())
}

#[test]
fn keeping_every_track_spends_audio_on_each() -> Result<()> {
    let clip = source(1920, 1080, 60.0, 60.0, 300);
    let one = plan(&clip, 50_000_000, CompressCodec::H264, false, None, 60.0)?;
    let all = plan(&clip, 50_000_000, CompressCodec::H264, true, None, 60.0)?;
    assert_eq!(all.audio_tracks, 3);
    assert!(all.video_kbps < one.video_kbps);
    Ok(())
}

#[test]
fn many_tracks_lower_the_audio_bitrate_before_refusing() -> Result<()> {
    let mut clip = source(1280, 720, 30.0, 19.0, 15);
    clip.audio_tracks = (0..26).map(|index| format!("Piste {index}")).collect();
    let plan = plan(&clip, 8_000_000, CompressCodec::H264, true, None, 19.0)?;
    assert_eq!(plan.audio_tracks, 26);
    assert!(plan.audio_kbps < audio_kbps_for(budget_kbps(8_000_000, 19.0)));
    assert!(plan.estimated_bytes(19.0) <= 8_000_000, "{plan:?}");
    Ok(())
}

#[test]
fn a_target_too_small_for_the_length_says_the_minimum() {
    let clip = source(1920, 1080, 60.0, 3_600.0, 3_000);
    let error = plan(&clip, 20_000_000, CompressCodec::H264, false, None, 3_600.0);
    assert!(
        matches!(error, Err(EngineError::TargetTooSmall { min_mb }) if min_mb > 20),
        "{error:?}"
    );
}

#[test]
fn a_source_already_under_the_target_is_copied() -> Result<()> {
    let clip = source(1280, 720, 30.0, 10.0, 5);
    let whole = plan(&clip, 500_000_000, CompressCodec::H264, false, None, 10.0)?;
    assert_eq!(whole.copy_bytes, Some(5_000_000));
    assert_eq!(whole.estimated_bytes(10.0), 5_000_000);
    let part = plan(&clip, 500_000_000, CompressCodec::H264, false, None, 5.0)?;
    assert_eq!(part.copy_bytes, None);
    assert!(part.video_kbps <= 4_000, "{part:?}");
    Ok(())
}

#[test]
fn a_copy_keeps_the_first_track_and_stays_under_the_target() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("palaclips-compress-copy-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir)?;
    let input = dir.join("source.mp4");
    crate::library::write_source(&input, 3);
    let info = probe_source(&input)?;
    let target = info.size_bytes + 1_000_000;
    let plan = plan(
        &info,
        target,
        CompressCodec::H264,
        false,
        None,
        info.duration_secs,
    )?;
    assert!(plan.copy_bytes.is_some());
    let request = CompressRequest {
        output: compressed_name(&input, target),
        source: input,
        target_bytes: target,
        codec: CompressCodec::H264,
        all_tracks: false,
        audio: None,
        start_secs: 0.0,
        end_secs: None,
        plan,
    };
    let result = compress(&request, &[], &mut |_| {}, &AtomicBool::new(false))?;
    assert_eq!(result.attempts, 0);
    assert!(result.bytes <= target);
    let out = probe_source(&request.output)?;
    assert_eq!(out.audio_tracks.len(), 1);
    assert!((out.duration_secs - info.duration_secs).abs() < 0.1);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_retry_lowers_the_bitrate_by_the_overshoot() {
    let plan = CompressPlan {
        width: 1280,
        height: 720,
        fps: 60,
        video_kbps: 2_500,
        audio_kbps: 128,
        audio_tracks: 1,
        copy_bytes: None,
    };
    let lower = retried_kbps(&plan, 21_000_000, 20_000_000, 60.0);
    assert!(lower < 2_500 && lower > 2_000, "{lower}");
    let estimated = CompressPlan {
        video_kbps: lower,
        ..plan
    };
    assert!(estimated.estimated_bytes(60.0) < 20_000_000);
}

#[test]
fn the_output_sits_next_to_the_source_with_the_target_size() {
    let dir = std::env::temp_dir().join(format!("palaclips-compress-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let source = dir.join("Fortnite_2026-10-23_12-00-00_replay.mp4");
    let first = compressed_name(&source, 20_000_000);
    assert_eq!(
        first,
        dir.join("Fortnite_2026-10-23_12-00-00_replay_20MB.mp4")
    );
    std::fs::write(&first, b"x").expect("write");
    assert_eq!(
        compressed_name(&source, 20_000_000),
        dir.join("Fortnite_2026-10-23_12-00-00_replay_20MB_2.mp4")
    );
    let exported = dir.join("Fortnite_2026-10-23_12-00-00_replay_20MB_2.part.mp4");
    std::fs::write(&exported, b"x").expect("write");
    assert_eq!(
        compressed_name(&source, 20_000_000),
        dir.join("Fortnite_2026-10-23_12-00-00_replay_20MB_3.mp4")
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn quality_follows_the_bits_per_pixel() {
    let plan = |kbps| CompressPlan {
        width: 1280,
        height: 720,
        fps: 60,
        video_kbps: kbps,
        audio_kbps: 128,
        audio_tracks: 1,
        copy_bytes: None,
    };
    assert_eq!(plan(6_000).quality(CompressCodec::H264), Quality::Good);
    assert_eq!(plan(4_000).quality(CompressCodec::H264), Quality::Fair);
    assert_eq!(plan(2_000).quality(CompressCodec::H264), Quality::Low);
    assert_eq!(plan(4_000).quality(CompressCodec::Av1), Quality::Good);
}

pub(in crate::library) fn svt() -> [EncoderInfo; 1] {
    [EncoderInfo {
        adapter: None,
        name: "libsvtav1".into(),
        description: String::new(),
        codec: VideoCodec::Av1,
        hardware: false,
        failure: None,
    }]
}

#[test]
fn a_compressed_clip_stays_under_its_target() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("palaclips-compress-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir)?;
    let input = dir.join("source.mp4");
    crate::library::write_source(&input, 4);
    let info = probe_source(&input)?;
    assert_eq!(info.audio_tracks.len(), 2);
    let target = 200_000;
    let plan = plan(
        &info,
        target,
        CompressCodec::Av1,
        false,
        None,
        info.duration_secs,
    )?;
    let request = CompressRequest {
        output: compressed_name(&input, target),
        source: input.clone(),
        target_bytes: target,
        codec: CompressCodec::Av1,
        all_tracks: false,
        audio: None,
        start_secs: 0.0,
        end_secs: None,
        plan,
    };
    let mut seen = Vec::new();
    let result = compress(
        &request,
        &svt(),
        &mut |step| seen.push(step),
        &AtomicBool::new(false),
    )?;
    assert!(result.bytes <= target, "{result:?}");
    assert_eq!(std::fs::metadata(&request.output)?.len(), result.bytes);
    let out = probe_source(&request.output)?;
    assert_eq!(out.audio_tracks.len(), 1);
    assert!(
        (out.duration_secs - info.duration_secs).abs() < 0.2,
        "{} {}",
        out.duration_secs,
        info.duration_secs
    );
    assert!(seen.last().is_some_and(|step| step.fraction == 1.0));
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_part_between_reordered_images_starts_on_the_asked_image() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("palaclips-reordered-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir)?;
    let input = dir.join("source.mp4");
    let source = crate::library::Source {
        reordered: 2,
        ..crate::library::Source::lasting(3)
    };
    source.write(&input);
    let info = probe_source(&input)?;
    let (codec, target) = (CompressCodec::Av1, 100_000);
    let request = CompressRequest {
        output: compressed_name(&input, target),
        source: input,
        target_bytes: target,
        codec,
        all_tracks: false,
        audio: None,
        start_secs: 0.95,
        end_secs: Some(2.0),
        plan: plan(&info, target, codec, false, None, 1.05)?,
    };
    compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false))?;
    assert!(first_luma(&request.output)? > 150);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_time_rounded_just_after_an_image_keeps_this_image_and_not_one_more() -> Result<()> {
    let dir = crate::library::scratch("compress", "rounded");
    let input = dir.join("source.mp4");
    crate::library::write_source(&input, 3);
    let info = probe_source(&input)?;
    let (codec, target) = (CompressCodec::Av1, 100_000);
    let request = CompressRequest {
        output: compressed_name(&input, target),
        source: input,
        target_bytes: target,
        codec,
        all_tracks: false,
        audio: None,
        start_secs: 0.967,
        end_secs: Some(1.967),
        plan: plan(&info, target, codec, false, None, 1.0)?,
    };
    compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false))?;
    let luma = first_luma(&request.output)?;
    assert!(luma.abs_diff(29 * 8) <= 4, "{luma}");
    assert_eq!(crate::library::image_count(&request.output)?, 30);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_late_track_among_the_mixed_ones_is_named_by_its_place_in_the_clip() -> Result<()> {
    let dir = crate::library::scratch("compress", "late-track");
    let input = dir.join("source.mp4");
    let source = crate::library::Source {
        tracks: 3,
        ..crate::library::Source::lasting(2)
    };
    source.write(&input);
    let info = probe_source(&input)?;
    let (codec, target) = (CompressCodec::Av1, 200_000);
    let audio = Some(AudioSelection {
        tracks: vec![2, 0],
        gains: Vec::new(),
    });
    let request = CompressRequest {
        output: compressed_name(&input, target),
        source: input,
        target_bytes: target,
        codec,
        all_tracks: false,
        plan: plan(&info, target, codec, false, audio.as_ref(), 2.0)?,
        audio,
        start_secs: 0.0,
        end_secs: None,
    };
    let job = Job {
        request: &request,
        encoders: &svt(),
        cancel: &AtomicBool::new(false),
        source: info,
        start: 0.0,
        end: 2.0,
        partial: dir.join("small.part.mp4"),
    };
    let mut encode = Encode::open(&job, &request.plan)?;
    assert!(encode.sounds.late(&request.source, 0.0).is_empty());
    encode.sounds.lose_sound_of(0, 1);
    assert_eq!(encode.sounds.late(&request.source, 0.0), [2]);
    drop(encode);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_cancelled_compression_leaves_no_file() -> Result<()> {
    let dir =
        std::env::temp_dir().join(format!("palaclips-compress-cancel-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir)?;
    let input = dir.join("source.mp4");
    crate::library::write_source(&input, 3);
    let info = probe_source(&input)?;
    let request = CompressRequest {
        output: compressed_name(&input, 500_000),
        source: input,
        target_bytes: 500_000,
        codec: CompressCodec::Av1,
        all_tracks: true,
        audio: None,
        start_secs: 0.0,
        end_secs: None,
        plan: plan(
            &info,
            500_000,
            CompressCodec::Av1,
            true,
            None,
            info.duration_secs,
        )?,
    };
    let result = compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(true));
    assert!(
        matches!(result, Err(EngineError::CompressCancelled)),
        "{result:?}"
    );
    assert!(!request.output.exists());
    assert!(!crate::library::partial_path(&request.output).exists());
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_compression_that_would_fill_the_disk_is_refused_before_it_is_written() -> Result<()> {
    let dir = crate::library::scratch("compress", "no-room");
    let input = dir.join("source.mp4");
    crate::library::write_source(&input, 3);
    let info = probe_source(&input)?;
    let target = 500_000;
    let request = CompressRequest {
        output: compressed_name(&input, target),
        plan: plan(
            &info,
            target,
            CompressCodec::Av1,
            true,
            None,
            info.duration_secs,
        )?,
        source: input,
        target_bytes: target,
        codec: CompressCodec::Av1,
        all_tracks: true,
        audio: None,
        start_secs: 0.0,
        end_secs: None,
    };
    let run = |free: u64| {
        FREE_BYTES.set(Some(free));
        let result = compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false));
        FREE_BYTES.set(None);
        result
    };
    let room = STOP_FREE_BYTES + request.plan.estimated_bytes(info.duration_secs);
    let refused = run(room - 1);
    let missing = matches!(
        refused,
        Err(EngineError::NotEnoughSpace { missing_mb: 1, .. })
    );
    assert!(missing, "{refused:?}");
    assert!(!crate::library::partial_path(&request.output).exists());
    run(room)?;
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_copy_takes_no_more_room_than_its_source() -> Result<()> {
    let (mut request, dir) = over_the_first_try("copy-room", |size| size * 2, true)?;
    let size = std::fs::metadata(&request.source)?.len();
    request.plan.copy_bytes = Some(size);
    let run = |free: u64| {
        FREE_BYTES.set(Some(free));
        let result = compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false));
        FREE_BYTES.set(None);
        result
    };
    let refused = run(STOP_FREE_BYTES + size - 1);
    let missing = matches!(refused, Err(EngineError::NotEnoughSpace { .. }));
    assert!(missing, "{refused:?}");
    assert_eq!(run(STOP_FREE_BYTES + size)?.attempts, 0, "copied");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_copy_that_finds_the_disk_full_meanwhile_is_not_encoded_instead() -> Result<()> {
    let (mut request, dir) = over_the_first_try("copy-late-room", |size| size * 2, true)?;
    request.plan.copy_bytes = Some(std::fs::metadata(&request.source)?.len());
    let source = probe_source(&request.source)?;
    let (start, end) = source.part(request.start_secs, request.end_secs);
    let job = Job {
        request: &request,
        encoders: &svt(),
        cancel: &AtomicBool::new(false),
        source,
        start,
        end,
        partial: partial_path(&request.output),
    };
    FREE_BYTES.set(Some(STOP_FREE_BYTES));
    let refused = job.write(&mut |_| {});
    FREE_BYTES.set(None);
    let missing = matches!(refused, Err(EngineError::NotEnoughSpace { .. }));
    assert!(missing, "{refused:?}");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_file_without_video_is_refused_clearly() {
    let dir = std::env::temp_dir().join(format!("palaclips-compress-text-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let text = dir.join("notes.mp4");
    std::fs::write(&text, b"pas une video").expect("write");
    assert!(matches!(probe_source(&text), Err(EngineError::NotAVideo)));
    std::fs::remove_dir_all(&dir).ok();
}

fn over_the_first_try(
    name: &str,
    target: fn(u64) -> u64,
    copied: bool,
) -> Result<(CompressRequest, PathBuf)> {
    let dir = crate::library::scratch("compress", name);
    let source = dir.join("source.mp4");
    crate::library::write_source(&source, 4);
    let info = probe_source(&source)?;
    let target = target(info.size_bytes);
    let mut plan = plan(&info, 200_000, CompressCodec::Av1, false, None, 4.0)?;
    plan.copy_bytes = copied.then_some(info.size_bytes);
    let request = CompressRequest {
        output: compressed_name(&source, target),
        source,
        target_bytes: target,
        codec: CompressCodec::Av1,
        all_tracks: copied,
        audio: None,
        start_secs: 0.0,
        end_secs: None,
        plan,
    };
    Ok((request, dir))
}

#[test]
fn a_target_no_try_reaches_is_refused_and_leaves_no_file() -> Result<()> {
    let (request, dir) = over_the_first_try("unreachable", |_| 1_000, false)?;
    let refused = compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false));
    assert!(
        matches!(refused, Err(EngineError::OverTarget)),
        "{refused:?}"
    );
    assert_eq!(std::fs::read_dir(&dir)?.count(), 1, "only the source stays");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_copy_above_the_target_is_encoded_again() -> Result<()> {
    let (request, dir) = over_the_first_try("copy-too-large", |size| size * 3 / 4, true)?;
    let result = compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false))?;
    let target = request.target_bytes;
    assert!(
        result.attempts >= 1 && result.bytes <= target,
        "{result:?} for {target}"
    );
    assert_eq!(std::fs::read_dir(&dir)?.count(), 2);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

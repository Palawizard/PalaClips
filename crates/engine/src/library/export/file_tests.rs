use super::*;
use crate::decode::interleaved;
use crate::library::{FREE_BYTES, STOP_FREE_BYTES, Source, probe_clip, write_source};

fn scratch(name: &str) -> PathBuf {
    crate::library::scratch("export", name)
}

fn request(dir: &Path, tracks: Vec<usize>, mix: bool) -> ExportRequest {
    ExportRequest {
        source: dir.join("source.mp4"),
        output: dir.join("cut.mp4"),
        start_secs: 1.2,
        end_secs: 3.0,
        precise: false,
        tracks,
        gains: Vec::new(),
        mix,
        mix_title: "Mix".into(),
        mix_kbps: 192,
    }
}

fn run(request: &ExportRequest) -> Result<Vec<f64>> {
    let mut seen = Vec::new();
    let exported = export_clip(
        request,
        &[],
        &mut |value| seen.push(value),
        &AtomicBool::new(false),
    )?;
    assert_eq!(exported, Losses::default());
    Ok(seen)
}

#[test]
fn a_fast_cut_starts_on_the_keyframe_and_keeps_the_chosen_tracks() -> Result<()> {
    let dir = scratch("fast");
    write_source(&dir.join("source.mp4"), 5);
    let progress = run(&request(&dir, vec![1], false))?;
    let info = probe_clip(&dir.join("cut.mp4"))?;
    assert!(
        (info.duration_secs - 2.0).abs() < 0.15,
        "{}",
        info.duration_secs
    );
    assert_eq!(info.tracks, ["Discord"]);
    assert_eq!(progress.last(), Some(&1.0));
    assert!(!partial_path(&dir.join("cut.mp4")).exists());
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_fast_cut_between_reordered_images_never_starts_after_the_asked_time() -> Result<()> {
    let dir = scratch("reordered");
    let source = Source {
        reordered: 2,
        ..Source::lasting(4)
    };
    source.write(&dir.join("source.mp4"));
    let mut asked = request(&dir, vec![0], false);
    asked.start_secs = 1.98;
    run(&asked)?;
    let kept = probe_clip(&dir.join("cut.mp4"))?.duration_secs;
    assert!((kept - 2.0).abs() < 0.15, "{kept}");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_fast_cut_keeps_the_sound_stored_before_its_first_image() -> Result<()> {
    let dir = scratch("lead");
    write_source(&dir.join("source.mp4"), 3);
    run(&request(&dir, vec![0, 1], false))?;
    let mut input = open_input(&dir.join("cut.mp4"))?;
    let bases: Vec<AVRational> = input.streams().iter().map(|s| s.time_base).collect();
    let mut first = [None; 3];
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        let stream = packet.stream_index as usize;
        first[stream].get_or_insert(seconds(packet.pts, bases[stream]));
    }
    drop(input);
    std::fs::remove_dir_all(&dir).ok();
    let [Some(image), Some(mix), Some(voice)] = first else {
        panic!("a stream has no packet: {first:?}");
    };
    assert!(mix <= image && voice <= image, "{first:?}");
    Ok(())
}

#[test]
fn a_cut_past_the_last_image_is_refused_and_leaves_no_file() {
    let dir = scratch("empty");
    write_source(&dir.join("source.mp4"), 3);
    let mut asked = request(&dir, vec![0], false);
    (asked.start_secs, asked.end_secs) = (8.0, 9.0);
    let refused = export_clip(&asked, &[], &mut |_| {}, &AtomicBool::new(false));
    assert!(
        matches!(refused, Err(EngineError::ExportEmpty)),
        "{refused:?}"
    );
    assert!(!asked.output.exists() && !partial_path(&asked.output).exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_whose_images_start_after_the_asked_start_is_told_late() -> Result<()> {
    let dir = scratch("late-start");
    let source = Source {
        image_pts: |pts| pts + 60,
        ..Source::lasting(4)
    };
    source.write(&dir.join("source.mp4"));
    let mut asked = request(&dir, vec![0], false);
    (asked.start_secs, asked.end_secs) = (0.5, 4.0);
    let exported = export_clip(&asked, &[], &mut |_| {}, &AtomicBool::new(false))?;
    let late = exported.late_start_secs.expect("told late");
    assert!((late - 1.5).abs() < 0.1, "{late}");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_late_track_among_the_chosen_ones_is_named_by_its_place_in_the_clip() -> Result<()> {
    let dir = scratch("late-track");
    let source = Source {
        tracks: 3,
        ..Source::lasting(2)
    };
    source.write(&dir.join("source.mp4"));
    let mut asked = request(&dir, vec![0, 2], true);
    (asked.start_secs, asked.end_secs) = (0.0, 2.0);
    let mut export = Export::open(&asked, &[], &partial_path(&asked.output))?;
    assert!(export.sounds.late(&asked.source, 0.0).is_empty());
    export.sounds.lose_sound_of(0, 1);
    assert_eq!(export.sounds.late(&asked.source, 0.0), [2]);
    drop(export);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_clip_that_stops_before_the_asked_end_is_told_shorter() -> Result<()> {
    let dir = scratch("shorter");
    write_source(&dir.join("source.mp4"), 3);
    let mut asked = request(&dir, vec![0], false);
    asked.end_secs = 5.0;
    let exported = export_clip(&asked, &[], &mut |_| {}, &AtomicBool::new(false))?;
    let missing = exported.missing_secs.expect("told shorter");
    assert!((missing - 2.0).abs() < 0.1, "{missing}");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_file_that_can_not_take_its_name_leaves_no_partial_file() {
    let dir = scratch("publish");
    let (partial, taken) = (dir.join("cut.part.mp4"), dir.join("cut.mp4"));
    std::fs::write(&partial, b"cut").expect("partial");
    std::fs::create_dir(&taken).expect("taken");
    assert!(publish(&partial, &taken).is_err());
    assert!(!partial.exists());
    std::fs::remove_dir_all(&dir).ok();
}

fn loudest(path: &Path) -> Result<f32> {
    let mut input = open_input(path)?;
    let (parameters, base) = {
        let sound = &input.streams()[1];
        (sound.codecpar().clone(), sound.time_base)
    };
    let (mut sound, mut resampler) = (decoder(&parameters, base)?, None);
    let mut loudest = 0.0_f32;
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        if packet.stream_index != 1 {
            continue;
        }
        for frame in frames(&mut sound, Some(&packet))? {
            let samples = interleaved(&frame, &mut resampler)?;
            loudest = samples.iter().fold(loudest, |most, s| most.max(s.abs()));
        }
    }
    Ok(loudest)
}

#[test]
fn each_mixed_track_keeps_its_own_volume() -> Result<()> {
    let dir = scratch("volumes");
    let source = Source {
        level: |track, _| [0.1, 0.6][track],
        ..Source::lasting(3)
    };
    source.write(&dir.join("source.mp4"));
    for (gains, expected) in [([0.0, 1.0], 0.6), ([1.0, 0.0], 0.1), ([1.0, 0.5], 0.4)] {
        let mut asked = request(&dir, vec![0, 1], true);
        asked.gains = gains.to_vec();
        run(&asked)?;
        let heard = loudest(&asked.output)?;
        assert!((heard - expected).abs() < 0.08, "{gains:?}: {heard}");
    }
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn mixed_tracks_become_one_titled_track() -> Result<()> {
    let dir = scratch("mix");
    write_source(&dir.join("source.mp4"), 5);
    run(&request(&dir, vec![0, 1], true))?;
    let info = probe_clip(&dir.join("cut.mp4"))?;
    assert_eq!(info.tracks, ["Mix"]);
    assert!(
        (info.duration_secs - 2.0).abs() < 0.15,
        "{}",
        info.duration_secs
    );
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn the_mixed_track_has_the_asked_bitrate() -> Result<()> {
    let dir = scratch("mix-bitrate");
    write_source(&dir.join("source.mp4"), 5);
    let mut weights = Vec::new();
    for kbps in [64, 320] {
        let mut asked = request(&dir, vec![0, 1], true);
        asked.mix_kbps = kbps;
        run(&asked)?;
        let input = open_input(&asked.output)?;
        weights.push(input.streams()[1].codecpar().bit_rate);
    }
    assert!(weights[0] < weights[1], "{weights:?}");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_cancelled_or_too_short_export_leaves_no_file() {
    let dir = scratch("cancel");
    write_source(&dir.join("source.mp4"), 3);
    let cancelled = export_clip(
        &request(&dir, vec![0], false),
        &[],
        &mut |_| {},
        &AtomicBool::new(true),
    );
    assert!(matches!(cancelled, Err(EngineError::ExportCancelled)));
    let mut short = request(&dir, vec![0], false);
    short.end_secs = 1.3;
    assert!(matches!(run(&short), Err(EngineError::ExportTooShort)));
    assert!(!dir.join("cut.mp4").exists());
    assert!(!partial_path(&dir.join("cut.mp4")).exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_cut_that_would_fill_the_disk_is_refused_before_it_is_written() {
    let dir = scratch("no-room");
    let source = dir.join("source.mp4");
    write_source(&source, 5);
    let whole = std::fs::metadata(&source).expect("source").len();
    let request = request(&dir, vec![0], false);
    FREE_BYTES.set(Some(STOP_FREE_BYTES + whole / 5));
    let mut progress = Vec::new();
    let refused = export_clip(
        &request,
        &[],
        &mut |value| progress.push(value),
        &AtomicBool::new(false),
    );
    let missing = matches!(refused, Err(EngineError::NotEnoughSpace { .. }));
    assert!(missing, "{refused:?}");
    assert!(progress.is_empty() && !partial_path(&request.output).exists());
    FREE_BYTES.set(Some(STOP_FREE_BYTES + whole / 2));
    run(&request).expect("less than half of the source");
    FREE_BYTES.set(None);
    std::fs::remove_dir_all(&dir).ok();
}

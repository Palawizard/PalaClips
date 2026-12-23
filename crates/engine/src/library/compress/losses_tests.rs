use super::tests::svt;
use super::*;
use crate::decode::{ffmpeg_error, seconds};
use crate::library::{Source, scratch, scratch_dir};

const REENCODED: u64 = 200_000;
const COPIED: u64 = 100_000_000;

struct Written {
    done: CompressResult,
    images: Vec<f64>,
    sounds: Vec<f64>,
}

fn written(source: &Source, file: &str, part: (f64, Option<f64>), target: u64) -> Result<Written> {
    let dir = scratch("compress", &format!("losses-{file}"));
    let input = dir.join(file);
    source.write(&input);
    let info = probe_source(&input)?;
    let codec = CompressCodec::Av1;
    let (start, end) = info.part(part.0, part.1);
    let request = CompressRequest {
        output: compressed_name(&input, target),
        source: input,
        target_bytes: target,
        codec,
        all_tracks: false,
        audio: None,
        start_secs: part.0,
        end_secs: part.1,
        plan: plan(&info, target, codec, false, None, end - start)?,
    };
    let done = compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false))?;
    let mut output = open_input(&request.output)?;
    let bases = [0, 1].map(|stream| output.streams()[stream].time_base);
    let mut dates = [Vec::new(), Vec::new()];
    while let Some(packet) = output.read_packet().map_err(ffmpeg_error)? {
        let stream = packet.stream_index as usize;
        dates[stream].push(seconds(packet.pts, bases[stream]));
    }
    drop(output);
    std::fs::remove_dir_all(&dir).ok();
    let [images, sounds] = dates;
    Ok(Written {
        done,
        images,
        sounds,
    })
}

fn near(told: Option<f64>, expected: f64) -> bool {
    told.is_some_and(|told| (told - expected).abs() < 0.1)
}

#[test]
fn a_clip_whose_images_start_after_the_chosen_start_is_told_late() -> Result<()> {
    let late = Source {
        image_pts: |pts| pts + 60,
        ..Source::lasting(4)
    };
    let part = (0.5, Some(4.0));
    let told = written(&late, "late.mp4", part, REENCODED)?.done.losses;
    assert!(near(told.late_start_secs, 1.5), "{told:?}");
    let usual = written(&Source::lasting(4), "usual.mp4", part, REENCODED)?;
    assert_eq!(usual.done.losses, Losses::default());
    Ok(())
}

#[test]
fn a_whole_file_keeps_the_sound_before_its_first_image_and_tells_it() -> Result<()> {
    let source = Source {
        image_pts: |pts| pts + 60,
        ..Source::lasting(4)
    };
    for (file, target) in [
        ("encoded.mp4", REENCODED),
        ("encoded.mkv", REENCODED),
        ("copied.mp4", COPIED),
        ("copied.mkv", COPIED),
    ] {
        let whole = written(&source, file, (0.0, None), target)?;
        assert_eq!(whole.done.attempts == 0, target == COPIED, "{file}");
        let late = whole.done.losses.late_start_secs;
        assert!(near(late, 2.0), "{file}: {late:?}");
        let (images, sounds) = (whole.images, whole.sounds);
        assert!(near(images.first().copied(), 2.0), "{file}: {images:?}");
        assert!(near(sounds.first().copied(), 0.0), "{file}: {sounds:?}");
        assert!(near(sounds.last().copied(), 4.0), "{file}: {sounds:?}");
    }
    Ok(())
}

#[test]
fn images_that_stop_before_the_chosen_end_are_told_only_when_an_end_was_chosen() -> Result<()> {
    let source = Source {
        image_seconds: Some(2),
        ..Source::lasting(4)
    };
    let chosen = written(&source, "chosen.mp4", (0.0, Some(3.5)), REENCODED)?;
    let told = chosen.done.losses;
    assert!(near(told.missing_secs, 1.5), "{told:?}");
    for (file, target) in [("short.mp4", REENCODED), ("short-copy.mp4", COPIED)] {
        let whole = written(&source, file, (0.0, None), target)?;
        assert_eq!(whole.done.losses, Losses::default(), "{file}");
    }
    Ok(())
}

#[test]
fn a_part_after_the_last_image_is_refused_and_leaves_no_file() -> Result<()> {
    let source = Source {
        image_seconds: Some(1),
        ..Source::lasting(4)
    };
    let refused = written(&source, "no-image.mp4", (2.0, Some(3.5)), REENCODED);
    assert!(matches!(refused, Err(EngineError::ExportEmpty)));
    let dir = scratch_dir("compress", "losses-no-image.mp4");
    assert_eq!(std::fs::read_dir(&dir)?.count(), 1, "only the source stays");
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_file_whose_clock_starts_anywhere_keeps_all_its_images() -> Result<()> {
    let source = Source {
        clock_starts_at_secs: 1.4,
        ..Source::lasting(3)
    };
    for (file, target, attempts) in [("encoded.ts", REENCODED, 1), ("copied.ts", COPIED, 0)] {
        let whole = written(&source, file, (0.0, None), target)?;
        assert_eq!(whole.done.attempts, attempts, "{file}");
        assert_eq!(whole.done.losses, Losses::default(), "{file}");
        let (first, last) = (whole.images[0], whole.images[whole.images.len() - 1]);
        assert!(first < 0.1 && last > 2.8, "{file}: {first} {last}");
    }
    Ok(())
}

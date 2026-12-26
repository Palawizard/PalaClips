use super::*;
use crate::config::AudioCodec;
use crate::decode::{decoder, frames};
use crate::library::{Container, Source, image_count, probe_clip, scratch};

const IMAGE_SECS: f64 = 1.0 / 30.0;

fn written(dir: &Path, sources: &[Source]) -> Vec<PathBuf> {
    let named = sources.iter().enumerate().map(|(index, source)| {
        let path = dir.join(format!("clip {index}.mp4"));
        source.write(&path);
        path
    });
    named.collect()
}

fn request(dir: &Path, sources: Vec<PathBuf>) -> JoinRequest {
    JoinRequest {
        sources,
        output: dir.join("joined.mp4"),
    }
}

fn join(request: &JoinRequest) -> Result<()> {
    join_clips(request, &mut |_| {}, &AtomicBool::new(false))
}

// The first moment when each track is heard again after `from`.
fn heard_after(path: &Path, from: f64) -> Vec<f64> {
    let mut input = open_input(path).expect("input");
    let sounds = Streams::of(&input).sounds;
    let mut decoders: Vec<_> = sounds
        .iter()
        .map(|sound| decoder(&sound.parameters, sound.time_base).expect("decoder"))
        .collect();
    let mut heard = vec![f64::INFINITY; sounds.len()];
    while let Some(packet) = input.read_packet().expect("packet") {
        let index = packet.stream_index as usize;
        let Some(track) = sounds.iter().position(|sound| sound.index == index) else {
            continue;
        };
        for frame in frames(&mut decoders[track], Some(&packet)).expect("frames") {
            let start = seconds(frame.best_effort_timestamp, sounds[track].time_base);
            // SAFETY: both codecs decode to planar floats, `nb_samples` of them in the first plane.
            let samples = unsafe {
                std::slice::from_raw_parts(frame.data[0].cast::<f32>(), frame.nb_samples as usize)
            };
            for (index, sample) in samples.iter().enumerate() {
                let at = start + index as f64 / f64::from(frame.sample_rate);
                if at >= from && sample.abs() > 0.1 {
                    heard[track] = heard[track].min(at);
                }
            }
        }
    }
    heard
}

fn dates(path: &Path, wanted: usize) -> Vec<f64> {
    let mut input = open_input(path).expect("input");
    let base = input.streams()[wanted].time_base;
    let mut dates = Vec::new();
    while let Some(packet) = input.read_packet().expect("packet") {
        if packet.stream_index as usize == wanted {
            dates.push(seconds(packet.pts, base));
        }
    }
    dates
}

#[test]
fn clips_joined_last_as_long_as_all_of_them_and_keep_every_track() {
    for codec in [AudioCodec::Aac, AudioCodec::Opus] {
        let dir = scratch("join", &format!("sum-{codec:?}"));
        let of = |seconds| Source {
            codec,
            tracks: 3,
            ..Source::lasting(seconds)
        };
        let clips = written(&dir, &[of(2), of(3), of(1)]);
        let lengths = clips
            .iter()
            .map(|clip| probe_clip(clip).expect("clip").duration_secs);
        let expected: f64 = lengths.sum();
        let images: usize = clips
            .iter()
            .map(|clip| image_count(clip).expect("images"))
            .sum();
        let request = request(&dir, clips);
        join(&request).expect("joined");
        let joined = probe_clip(&request.output).expect("joined");
        assert!(
            (joined.duration_secs - expected).abs() <= IMAGE_SECS,
            "{} for {expected}",
            joined.duration_secs
        );
        assert_eq!(joined.tracks, ["Mix", "Discord", "Jeu"]);
        assert_eq!(image_count(&request.output).expect("images"), images);
        assert!(!partial_path(&request.output).exists());
        assert!(request.sources.iter().all(|source| source.exists()));
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn images_and_sounds_of_the_last_clips_stay_together() {
    for codec in [AudioCodec::Aac, AudioCodec::Opus] {
        let dir = scratch("join", &format!("sync-{codec:?}"));
        let of = |level| Source {
            codec,
            level,
            ..Source::lasting(2)
        };
        let silent = |_, _| 0.0;
        // Each track starts at its own time, one second into the last clip or a little later.
        let last = |track: usize, at: f64| {
            if at >= 1.0 + track as f64 * 0.25 {
                0.5
            } else {
                0.0
            }
        };
        let clips = written(&dir, &[of(silent), of(silent), of(last)]);
        let before: f64 = clips[..2]
            .iter()
            .map(|clip| probe_clip(clip).expect("clip").duration_secs)
            .sum();
        let alone = heard_after(&clips[2], 0.0);
        let request = request(&dir, clips);
        join(&request).expect("joined");
        let joined = heard_after(&request.output, 0.0);
        assert_eq!(joined.len(), 2);
        for (joined, alone) in joined.iter().zip(&alone) {
            assert!(
                (joined - before - alone).abs() < 0.002,
                "{joined} for {before} + {alone}"
            );
        }
        let images = dates(&request.output, 0);
        assert!(
            (images[120] - before).abs() < 0.002,
            "{} for {before}",
            images[120]
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn a_joint_adds_no_hole_to_the_sound() {
    for codec in [AudioCodec::Aac, AudioCodec::Opus] {
        let dir = scratch("join", &format!("joint-{codec:?}"));
        let of = || Source {
            codec,
            ..Source::lasting(2)
        };
        let request = request(&dir, written(&dir, &[of(), of()]));
        join(&request).expect("joined");
        let clip = &request.sources[0];
        let length = probe_clip(clip).expect("clip").duration_secs;
        for track in [1, 2] {
            // The sound of a clip may stop before its images.
            let last = dates(clip, track).into_iter().fold(0.0, f64::max);
            let dates = dates(&request.output, track);
            let steps = dates.windows(2).map(|pair| pair[1] - pair[0]);
            let largest = steps.clone().fold(0.0, f64::max);
            let smallest = steps.fold(1.0, f64::min);
            let left = length - last + 0.001;
            assert!(
                smallest > 0.0 && largest < left,
                "{smallest} to {largest} s, {left} s at most"
            );
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn recordings_and_reordered_images_are_joined_too() {
    let recorded = || Source {
        container: Container::Recorded,
        ..Source::lasting(2)
    };
    let reordered = || Source {
        reordered: 2,
        ..Source::lasting(2)
    };
    for (name, clips) in [
        ("recorded", [recorded(), Source::lasting(2)]),
        ("reordered", [reordered(), reordered()]),
    ] {
        let dir = scratch("join", name);
        let request = request(&dir, written(&dir, &clips));
        join(&request).expect(name);
        let images = dates(&request.output, 0);
        assert_eq!(images.len(), 120, "{name}");
        let last = images.into_iter().fold(0.0, f64::max);
        assert!((last - 4.0).abs() < 0.1, "{name}: {last}");
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn clips_that_differ_are_refused_with_the_reason_and_no_file() {
    let opus = Source {
        codec: AudioCodec::Opus,
        ..Source::lasting(1)
    };
    let more_tracks = Source {
        tracks: 3,
        ..Source::lasting(1)
    };
    for (name, other, expected) in [
        ("sound", opus, JoinDifference::Sound),
        ("tracks", more_tracks, JoinDifference::Tracks),
    ] {
        let dir = scratch("join", &format!("refused-{name}"));
        let request = request(&dir, written(&dir, &[Source::lasting(1), other]));
        let refused = join(&request).expect_err(name);
        let EngineError::JoinRefused {
            difference,
            clip,
            first,
        } = refused
        else {
            panic!("{refused}");
        };
        assert_eq!(difference, expected);
        assert_eq!((clip.as_str(), first.as_str()), ("clip 1", "clip 0"));
        assert!(check_join(&request.sources).is_err());
        assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn each_difference_between_images_has_its_own_reason() {
    let dir = scratch("join", "differences");
    let clips = written(&dir, &[Source::lasting(1), Source::lasting(1)]);
    let first = Clip::open(&clips[0]).expect("first");
    let differs = |change: fn(&mut Stream)| {
        let mut other = Clip::open(&clips[1]).expect("other");
        change(other.streams.video_mut().expect("video"));
        other.differs_from(&first).expect("compared")
    };
    assert_eq!(differs(|_| {}), None);
    assert_eq!(
        differs(|video| {
            // SAFETY: an owned copy whose plain field changes.
            unsafe { (*video.parameters.as_mut_ptr()).codec_id = ffi::AV_CODEC_ID_HEVC }
        }),
        Some(JoinDifference::Codec)
    );
    assert_eq!(
        differs(|video| {
            // SAFETY: an owned copy whose plain field changes.
            unsafe { (*video.parameters.as_mut_ptr()).width += 2 }
        }),
        Some(JoinDifference::Size)
    );
    assert_eq!(
        differs(|video| video.rate = Some(rsmpeg::avutil::ra(60, 1))),
        Some(JoinDifference::Fps)
    );
    assert_eq!(
        differs(|video| {
            // SAFETY: the header of an owned copy has at least one byte.
            unsafe { *(*video.parameters.as_mut_ptr()).extradata ^= 1 }
        }),
        Some(JoinDifference::Encoder)
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_joining_that_is_cancelled_or_fails_leaves_no_file() {
    let dir = scratch("join", "cancelled");
    let mut request = request(
        &dir,
        written(&dir, &[Source::lasting(1), Source::lasting(1)]),
    );
    let cancel = AtomicBool::new(false);
    let mut stop_halfway = |done: f64| cancel.store(done > 0.5, Ordering::Relaxed);
    let stopped = join_clips(&request, &mut stop_halfway, &cancel);
    assert!(matches!(stopped, Err(EngineError::ExportCancelled)));
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 2);
    request.sources.push(dir.join("gone.mp4"));
    assert!(matches!(join(&request), Err(EngineError::FileMissing)));
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

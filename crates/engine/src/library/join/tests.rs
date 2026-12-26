use super::*;
use crate::config::AudioCodec;
use crate::decode::{decoder, frames};
use crate::library::{
    Container, FREE_BYTES, STOP_FREE_BYTES, Source, image_count, probe_clip, scratch,
};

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
    for (codec, container, reordered) in [
        (AudioCodec::Aac, Container::Usual, 0),
        (AudioCodec::Opus, Container::Usual, 0),
        (AudioCodec::Aac, Container::Usual, 2),
        (AudioCodec::Aac, Container::Recorded, 0),
    ] {
        let name = format!("sync-{codec:?}-{container:?}-{reordered}");
        let dir = scratch("join", &name);
        let of = |level| Source {
            codec,
            container,
            reordered,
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
fn a_sound_that_ends_before_or_after_the_images_keeps_the_next_clip_in_time() {
    type SoundSecs = fn(usize, i32) -> (f64, f64);
    let ends: [(&str, SoundSecs); 2] = [
        ("before", |track, secs| {
            (0.0, f64::from(secs) - 0.3 * track as f64)
        }),
        ("after", |track, secs| {
            (0.0, f64::from(secs) + 0.3 * track as f64)
        }),
    ];
    for (name, sound_secs) in ends {
        let dir = scratch("join", &format!("sound-ends-{name}"));
        let silent = Source {
            level: |_, _| 0.0,
            sound_secs,
            ..Source::lasting(2)
        };
        let request = request(&dir, written(&dir, &[silent, Source::lasting(2)]));
        join(&request).expect(name);
        let before = probe_clip(&request.sources[0]).expect("clip").duration_secs;
        let alone = heard_after(&request.sources[1], 0.0);
        for (joined, alone) in heard_after(&request.output, 0.0).iter().zip(alone) {
            let late = joined - before - alone;
            assert!(late.abs() < 0.03, "{name}: {late} s");
        }
        for track in [1, 2] {
            let dates = dates(&request.output, track);
            assert!(dates.windows(2).all(|pair| pair[1] > pair[0]), "{name}");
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
    use JoinDifference::{Fps, Size, Sound, Tracks};
    let usual = || Source::lasting(1);
    let opus = Source {
        codec: AudioCodec::Opus,
        ..usual()
    };
    let more_tracks = Source {
        tracks: 3,
        ..usual()
    };
    let titled = |titles| Source { titles, ..usual() };
    let larger = Source {
        width: 640,
        ..usual()
    };
    let faster = Source { fps: 60, ..usual() };
    for (name, other, expected) in [
        ("sound", opus, Sound),
        ("tracks", more_tracks, Tracks),
        ("names", titled(["Mix", "Spotify", "Jeu"]), Tracks),
        ("order", titled(["Discord", "Mix", "Jeu"]), Tracks),
        ("size", larger, Size),
        ("fps", faster, Fps),
    ] {
        let dir = scratch("join", &format!("refused-{name}"));
        let request = request(&dir, written(&dir, &[usual(), other]));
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
fn a_clip_that_skipped_images_still_has_the_fps_of_the_others() {
    let dir = scratch("join", "skipped");
    let skipping = Source {
        image_pts: |pts| pts + pts / 10,
        image_dts: |dts| dts + dts / 10,
        ..Source::lasting(3)
    };
    let request = request(&dir, written(&dir, &[Source::lasting(3), skipping]));
    let average = |clip: &Path| Clip::open(clip).expect("clip").streams.fps();
    let average = average(&request.sources[1]).expect("fps");
    assert!(average < 29.0, "{average}: nothing was skipped");
    join(&request).expect("joined");
    let both = request.sources.iter();
    let images: usize = both.map(|clip| image_count(clip).expect("images")).sum();
    assert_eq!(image_count(&request.output).expect("images"), images);
    let both = request.sources.iter();
    let lasting = |clip: &Path| probe_clip(clip).expect("clip").duration_secs;
    let expected: f64 = both.map(|clip| lasting(clip)).sum();
    let joined = lasting(&request.output);
    assert!(
        (joined - expected).abs() <= IMAGE_SECS,
        "{joined} for {expected}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

fn decoded_images(path: &Path) -> Vec<f64> {
    let mut input = open_input(path).expect("input");
    let (parameters, base) = {
        let stream = &input.streams()[0];
        (stream.codecpar().clone(), stream.time_base)
    };
    let mut images = decoder(&parameters, base).expect("decoder");
    let mut seen = Vec::new();
    loop {
        let packet = input.read_packet().expect("packet");
        if packet
            .as_ref()
            .is_some_and(|packet| packet.stream_index != 0)
        {
            continue;
        }
        let decoded = frames(&mut images, packet.as_ref()).expect("decoded");
        seen.extend(
            decoded
                .iter()
                .map(|frame| seconds(frame.best_effort_timestamp, base)),
        );
        if packet.is_none() {
            return seen;
        }
    }
}

#[test]
fn every_image_is_decoded_in_order_past_the_joint_for_each_codec_of_a_clip() {
    crate::encode::route_ffmpeg_logs();
    for image_codec in [c"libopenh264", c"libkvazaar", c"libsvtav1"] {
        let dir = scratch(
            "join",
            &format!("decoded-{}", image_codec.to_string_lossy()),
        );
        let of = |seconds| Source {
            image_codec,
            // The HEVC encoder takes nothing but multiples of 8.
            height: 184,
            ..Source::lasting(seconds)
        };
        let request = request(&dir, written(&dir, &[of(1), of(2)]));
        join(&request).expect("joined");
        let seen = decoded_images(&request.output);
        assert_eq!(seen.len(), 90, "{image_codec:?}");
        let steps = seen.windows(2).map(|pair| pair[1] - pair[0]);
        for step in steps {
            assert!((step - IMAGE_SECS).abs() < 0.002, "{image_codec:?}: {step}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}

fn of_clip(refused: Result<()>) -> (String, EngineError) {
    match refused {
        Err(EngineError::OfClip { clip, error }) => (clip, *error),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_cut_clip_is_named_and_leaves_no_file() {
    for cut in [0, 1] {
        let dir = scratch("join", &format!("cut-{cut}"));
        let source = || Source {
            container: Container::Faststart,
            ..Source::lasting(4)
        };
        let request = request(&dir, written(&dir, &[source(), source()]));
        let bytes = std::fs::read(&request.sources[cut]).expect("read");
        let kept = &bytes[..bytes.len() * 55 / 100];
        std::fs::write(&request.sources[cut], kept).expect("cut");
        check_join(&request.sources).expect("its header is whole");
        let (clip, error) = of_clip(join(&request));
        assert_eq!(clip, format!("clip {cut}.mp4"));
        assert!(matches!(error, EngineError::ClipDamaged(_)), "{error}");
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
        differs(|video| {
            let faster = Some(rsmpeg::avutil::ra(60, 1));
            (video.rate, video.nominal_rate) = (faster, faster);
        }),
        Some(JoinDifference::Fps)
    );
    assert_eq!(
        differs(|video| {
            let broadcast = Some(rsmpeg::avutil::ra(30_000, 1001));
            (video.rate, video.nominal_rate) = (broadcast, broadcast);
        }),
        None,
        "29.97 goes with 30"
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
    let (clip, error) = of_clip(join(&request));
    assert_eq!(clip, "gone.mp4");
    assert!(matches!(error, EngineError::FileMissing));
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_joining_that_would_fill_the_disk_is_refused_before_it_is_written() {
    let dir = scratch("join", "no-room");
    let request = request(
        &dir,
        written(&dir, &[Source::lasting(1), Source::lasting(1)]),
    );
    let size = |clip: &PathBuf| std::fs::metadata(clip).expect("clip").len();
    let room = STOP_FREE_BYTES + request.sources.iter().map(size).sum::<u64>();
    let run = |free: u64| {
        FREE_BYTES.set(Some(free));
        let joined = join(&request);
        FREE_BYTES.set(None);
        joined
    };
    let refused = run(room - 1);
    let missing = matches!(
        refused,
        Err(EngineError::NotEnoughSpace { missing_mb: 1, .. })
    );
    assert!(missing, "{refused:?}");
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 2);
    run(room).expect("just enough");
    std::fs::remove_dir_all(&dir).ok();
}

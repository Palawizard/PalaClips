use std::ops::Range;

use rsmpeg::ffi;

use super::*;
use crate::decode::{open_input, seconds};

fn damage_images(path: &Path, times: &[Range<f64>]) {
    damage(path, ffi::AVMEDIA_TYPE_VIDEO, times);
}

fn damage(path: &Path, kind: ffi::AVMediaType, times: &[Range<f64>]) {
    let mut input = open_input(path).expect("input");
    let mut damaged = Vec::new();
    while let Some(packet) = input.read_packet().expect("packet") {
        let stream = &input.streams()[packet.stream_index as usize];
        let concerned = stream.codecpar().codec_type == kind;
        let at = seconds(packet.pts, stream.time_base);
        if concerned && times.iter().any(|range| range.contains(&at)) {
            damaged.push(packet.pos as usize..(packet.pos + i64::from(packet.size)) as usize);
        }
    }
    drop(input);
    let mut bytes = std::fs::read(path).expect("read");
    assert!(!damaged.is_empty());
    for range in damaged {
        bytes[range].fill(if kind == ffi::AVMEDIA_TYPE_VIDEO {
            0
        } else {
            0xff
        });
    }
    std::fs::write(path, bytes).expect("write");
}

fn failed_with(bench: &Bench, cause: &str) {
    match bench.event() {
        Event::Failed(EngineError::ClipDamaged(detail)) => assert_eq!(detail, cause),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_seek_among_unreadable_images_keeps_the_player_usable() {
    let folder = Bench::folder("player-damaged");
    let path = folder.join("clip.mp4");
    write_source(&path, 2);
    damage_images(&path, &[1.0..2.0]);
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    bench.opened();
    bench.shown();
    for _ in 0..5 {
        bench.player().seek(1.5);
        match bench.event() {
            Event::Unreadable { at_secs } => assert_eq!(at_secs, 1.5),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(bench.player().stats().shown, 1);
    bench.player().seek(0.5);
    assert!((bench.shown() - 0.5).abs() < 0.005);
}

#[test]
fn playback_goes_on_after_a_seek_into_an_unreadable_end() {
    let folder = Bench::folder("player-damaged-end");
    let path = folder.join("clip.mp4");
    write_source(&path, 2);
    damage_images(&path, &[1.0..2.0]);
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    bench.opened();
    bench.shown();
    bench.player().play();
    bench.player().seek(1.5);
    assert!(matches!(bench.event(), Event::Unreadable { at_secs: 1.5 }));
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    assert!((bench.player().position_secs() - 2.0).abs() < 0.1);
}

#[test]
fn playback_goes_through_separate_unreadable_parts() {
    let folder = Bench::folder("player-parts");
    let path = folder.join("clip.mp4");
    write_source(&path, 6);
    damage_images(&path, &[1.01..1.99, 2.01..5.2]);
    let bench = Bench::play_from(folder, 1.97, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    let shown = bench.shown();
    assert!((shown - 1.0).abs() < 0.005, "{shown}");
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    assert!((bench.player().position_secs() - 6.0).abs() < 0.1);
    assert!(bench.player().stats().unreadable > 100);
}

#[test]
fn unreadable_sound_is_counted_and_does_not_stop_playback() {
    let folder = Bench::folder("player-damaged-sound");
    let path = folder.join("clip.mp4");
    write_source(&path, 2);
    damage(&path, ffi::AVMEDIA_TYPE_AUDIO, &[0.5..1.0]);
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    bench.opened();
    let mut damaged = Vec::new();
    let mut next = || loop {
        match bench.event() {
            Event::SoundUnreadable { track } => damaged.push(track),
            other => break other,
        }
    };
    assert!(matches!(next(), Event::Shown { .. }));
    bench.player().play();
    assert!(matches!(next(), Event::Ended { incomplete: false }));
    assert_eq!(damaged, [0, 1], "one damaged part by track, told once");
    let stats = bench.player().stats();
    assert!(stats.unreadable_sounds > 20, "{stats:?}");
    assert_eq!(stats.unreadable, 0);
}

#[test]
fn a_long_unreadable_part_stops_the_player() {
    let folder = Bench::folder("player-long-damage");
    let path = folder.join("clip.mp4");
    write_source(&path, 6);
    damage_images(&path, &[1.0..6.0]);
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    bench.shown();
    bench.player().seek(1.5);
    failed_with(&bench, "too many unreadable images in a row");
}

#[test]
fn a_clip_without_any_readable_image_is_reported() {
    let folder = Bench::folder("player-unreadable");
    let path = folder.join("clip.mp4");
    write_source(&path, 2);
    damage_images(&path, &[0.0..2.0]);
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    bench.opened();
    failed_with(&bench, "no readable image at this place");
}

fn content_end(path: &Path) -> f64 {
    let mut input = open_input(path).expect("input");
    let mut end = 0.0f64;
    while let Ok(Some(packet)) = input.read_packet() {
        let time_base = input.streams()[packet.stream_index as usize].time_base;
        end = end.max(seconds(packet.dts + packet.duration, time_base));
    }
    end
}

#[test]
fn an_interrupted_recording_plays_to_the_end_of_its_content() {
    let folder = Bench::folder("player-interrupted");
    let source = Source {
        container: Container::Unfinished,
        ..Source::lasting(4)
    };
    let path = folder.join("clip.mp4");
    source.write(&path);
    let end = content_end(&path);
    assert!((2.0..4.1).contains(&end), "{end}");
    let bench = Bench::play_from(folder, 1.5, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    bench.shown();
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    let last = bench.player().position_secs();
    assert!((last - end).abs() < 0.1, "{last} {end}");
}

fn cut_folder(name: &str, image_pts: fn(i64) -> i64) -> PathBuf {
    let folder = Bench::folder(name);
    let path = folder.join("clip.mp4");
    let source = Source {
        image_pts,
        container: Container::Faststart,
        ..Source::lasting(6)
    };
    source.write(&path);
    let bytes = std::fs::read(&path).expect("read");
    std::fs::write(&path, &bytes[..bytes.len() * 55 / 100]).expect("write");
    folder
}

fn cut_clip(name: &str, image_pts: fn(i64) -> i64) -> Bench {
    let folder = cut_folder(name, image_pts);
    let end = content_end(&folder.join("clip.mp4"));
    assert!((2.1..5.0).contains(&end), "{end}");
    let bench = Bench::play_from(folder, 2.0, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    bench.shown();
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: true }));
    let last = bench.player().position_secs();
    assert!((last - end).abs() < 0.1, "{last} {end}");
    bench
}

#[test]
fn a_cut_file_ends_early_and_can_be_played_again() {
    let bench = cut_clip("player-cut", |pts| pts);
    bench.player().play();
    assert!(bench.shown() < 0.005);
}

#[test]
fn a_seek_into_the_missing_part_of_a_file_keeps_the_player_usable() {
    let folder = cut_folder("player-cut-seek", |pts| pts);
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    bench.shown();
    bench.player().seek(5.5);
    assert!(matches!(bench.event(), Event::Unreadable { at_secs: 5.5 }));
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: true }));
    bench.player().seek(1.0);
    assert!((bench.shown() - 1.0).abs() < 0.005);
}

#[test]
fn opening_a_clip_in_its_missing_part_is_reported() {
    let folder = cut_folder("player-cut-open", |pts| pts);
    let bench = Bench::play_from(folder, 5.5, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    failed_with(&bench, "no readable image at this place");
}

#[test]
fn an_image_dated_too_late_does_not_hide_that_a_file_is_cut() {
    cut_clip("player-cut-misdated", |pts| pts + 90 * i64::from(pts == 70));
}

fn misdated_clip(name: &str, image_pts: fn(i64) -> i64) -> Bench {
    let folder = Bench::folder(name);
    let source = Source {
        image_pts,
        container: Container::Unfinished,
        ..Source::lasting(8)
    };
    source.write(&folder.join("clip.mp4"));
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    bench.shown();
    bench
}

#[test]
fn images_dated_too_late_do_not_freeze_the_next_ones() {
    let dates: [fn(i64) -> i64; 2] = [
        |pts| pts + 180 * i64::from((10..20).contains(&pts)),
        |pts| pts + 6_000 * i64::from((10..20).contains(&pts)),
    ];
    for (index, image_pts) in dates.into_iter().enumerate() {
        let bench = misdated_clip(&format!("player-misdated-{index}"), image_pts);
        bench.player().play();
        let started = Instant::now();
        let next_ones = |stats: &Stats| stats.shown + stats.skipped > 30;
        while !next_ones(&bench.player().stats()) {
            assert!(started.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(5));
        }
        // Frozen on the first wrong date, they would only come after 6 s.
        let position = bench.player().position_secs();
        assert!(position < 4.0, "{position}");
        assert_eq!(bench.player().stats().unreadable, 10);
    }
}

#[test]
fn a_long_misdated_part_is_like_an_unreadable_one() {
    let bench = misdated_clip("player-long-misdated", |pts| {
        if pts < 30 { pts } else { pts + 300 }
    });
    bench.player().seek(1.5);
    failed_with(&bench, "too many unreadable images in a row");
}

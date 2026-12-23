use std::path::PathBuf;

use super::*;
use crate::library::{Container, ExportRequest, Source, TrackCache, export_clip};

const SECONDS: i32 = 6;

fn scratch(name: &str) -> PathBuf {
    crate::library::scratch("peaks", name)
}

fn level(track: usize, at: f64) -> f32 {
    match track {
        0 => ((at * 3.0).sin().abs() * 0.7) as f32,
        1 => ((at * 5.0).cos().abs() * 0.4) as f32,
        _ => 0.0,
    }
}

fn three_tracks() -> Source {
    Source {
        level,
        tracks: 3,
        ..Source::lasting(SECONDS)
    }
}

fn peaks(clip: &Path, track: usize) -> Result<Option<Vec<u8>>> {
    clip_peaks(clip, track, &AtomicBool::new(false))
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).expect("dir").flatten();
    entries.map(|entry| entry.path()).collect()
}

// The packets are copied as they are, in the same time base: no gap is allowed.
fn draws_the_same_as_the_extracted_tracks(clip: &Path) -> Vec<Vec<u8>> {
    let dir = clip.parent().expect("dir");
    let before = files_in(dir);
    let read = |track| peaks(clip, track).expect("read").expect("track");
    let drawn: Vec<Vec<u8>> = (0..3).map(read).collect();
    assert_eq!(files_in(dir), before, "nothing is written");
    assert_eq!(peaks(clip, 3).expect("read"), None, "no such track");

    let cache = TrackCache::new(dir.join("tracks"), u64::MAX);
    let extracted = cache.tracks(clip).expect("tracks");
    assert_eq!(extracted.len(), drawn.len());
    for (track, (file, drawn)) in extracted.iter().zip(&drawn).enumerate() {
        let expected = track_peaks(Path::new(&file.path)).expect("peaks");
        assert_eq!(drawn.len(), PEAK_BINS);
        assert!(*drawn == expected, "{clip:?}, track {track}");
    }
    std::fs::remove_dir_all(dir.join("tracks")).expect("clean");
    drawn
}

#[test]
fn a_clip_draws_the_same_waves_as_its_extracted_tracks() {
    let dir = scratch("containers");
    for (name, container) in [
        ("usual", Container::Usual),
        ("faststart", Container::Faststart),
        ("recorded", Container::Recorded),
        ("unfinished", Container::Unfinished),
    ] {
        let clip = dir.join(format!("{name}.mp4"));
        let source = Source {
            container,
            ..three_tracks()
        };
        source.write(&clip);
        let drawn = draws_the_same_as_the_extracted_tracks(&clip);
        let loudest = |track: usize| drawn[track].iter().max().copied().expect("bins");
        assert!(loudest(0) > loudest(1) && loudest(1) > 50, "{name}");
        assert_eq!(loudest(2), 0, "{name}: a silent track is flat");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_late_or_shorter_track_draws_the_same_wave_as_once_extracted() {
    let dir = scratch("late");
    let clip = dir.join("clip.mp4");
    let source = Source {
        sound_secs: |track, seconds| [(0.0, seconds.into()), (2.0, 6.0), (0.0, 2.5)][track],
        level: |_, at| level(0, at),
        ..three_tracks()
    };
    source.write(&clip);
    let drawn = draws_the_same_as_the_extracted_tracks(&clip);
    assert!(drawn.iter().all(|wave| wave.iter().any(|peak| *peak > 50)));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_cut_clip_draws_the_same_waves_as_its_extracted_tracks() -> Result<()> {
    let dir = scratch("cut");
    let request = ExportRequest {
        source: dir.join("source.mp4"),
        output: dir.join("cut.mp4"),
        start_secs: 1.3,
        end_secs: 4.0,
        precise: false,
        tracks: vec![0, 1, 2],
        gains: Vec::new(),
        mix: false,
        mix_title: String::new(),
        mix_kbps: 192,
    };
    three_tracks().write(&request.source);
    export_clip(&request, &[], &mut |_| {}, &AtomicBool::new(false))?;
    draws_the_same_as_the_extracted_tracks(&request.output);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_wave_is_high_where_the_track_is_loud() -> Result<()> {
    let dir = scratch("places");
    let clip = dir.join("clip.mp4");
    let source = Source {
        level: |track, at| if (at < 3.0) == (track == 0) { 0.5 } else { 0.0 },
        ..three_tracks()
    };
    source.write(&clip);
    let (quarter, rest) = (PEAK_BINS / 4, PEAK_BINS * 3 / 4);
    for (track, loud, quiet) in [(0, quarter, rest), (1, rest, quarter)] {
        let wave = peaks(&clip, track)?.expect("track");
        assert!(wave[loud].abs_diff(128) < 10, "{track}: {}", wave[loud]);
        assert!(wave[quiet] < 5, "{track}: {}", wave[quiet]);
    }
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_cancelled_reading_stops_and_lets_go_of_the_clip() -> Result<()> {
    let dir = scratch("cancel");
    let clip = dir.join("clip.mp4");
    three_tracks().write(&clip);
    assert_eq!(clip_peaks(&clip, 0, &AtomicBool::new(true))?, None);
    std::fs::remove_file(&clip)?;
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_reading_already_started_stops_at_the_next_packet() -> Result<()> {
    const PACKETS: u32 = 5;
    let dir = scratch("cancel-started");
    let clip = dir.join("clip.mp4");
    three_tracks().write(&clip);
    let mut asked = 0;
    let read = read_peaks(&clip, 0, || {
        asked += 1;
        asked > PACKETS
    })?;
    assert!(read.is_none(), "read to its end");
    assert_eq!(asked, PACKETS + 1);
    std::fs::remove_file(&clip)?;
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

fn whole_numbers_wav() -> Vec<u8> {
    const RATE: u32 = 48_000;
    let samples = [i16::MAX / 2; RATE as usize].map(i16::to_le_bytes);
    let sound = samples.as_flattened();
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + sound.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    for value in [1_u16, 1] {
        wav.extend(value.to_le_bytes());
    }
    for value in [RATE, RATE * 2] {
        wav.extend(value.to_le_bytes());
    }
    for value in [2_u16, 16] {
        wav.extend(value.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend((sound.len() as u32).to_le_bytes());
    wav.extend(sound);
    wav
}

#[test]
fn a_sound_in_another_format_is_an_error_and_not_a_flat_wave() -> Result<()> {
    let dir = scratch("format");
    let clip = dir.join("clip.wav");
    std::fs::write(&clip, whole_numbers_wav())?;
    let read = peaks(&clip, 0);
    assert!(
        matches!(read, Err(EngineError::Read(_))),
        "flat: {}",
        read.is_ok_and(|wave| wave.is_some_and(|wave| wave.iter().all(|peak| *peak == 0)))
    );
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_damaged_track_is_an_error_and_leaves_the_others_readable() -> Result<()> {
    let dir = scratch("damaged");
    let clip = dir.join("clip.mp4");
    three_tracks().write(&clip);
    let mut input = open_input(&clip)?;
    let damaged = Streams::of(&input).sounds[1].index;
    let mut bytes = std::fs::read(&clip)?;
    while let Some(packet) = input.read_packet().map_err(ffmpeg_error)? {
        if packet.stream_index as usize == damaged {
            let from = packet.pos as usize;
            bytes[from..from + packet.size as usize].fill(0xff);
        }
    }
    drop(input);
    std::fs::write(&clip, bytes)?;
    assert!(peaks(&clip, 0)?.is_some());
    assert!(matches!(peaks(&clip, 1), Err(EngineError::Read(_))));
    assert!(peaks(&clip, 2)?.is_some());
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_file_that_is_not_a_clip_is_an_error() {
    let dir = scratch("stranger");
    let file = dir.join("clip.mp4");
    std::fs::write(&file, b"not a video").expect("write");
    assert!(peaks(&file, 0).is_err());
    assert!(peaks(&dir.join("missing.mp4"), 0).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_peaks_of_an_extracted_track_are_kept_beside_it() -> Result<()> {
    let dir = scratch("kept");
    let clip = dir.join("clip.mp4");
    three_tracks().write(&clip);
    let tracks = TrackCache::new(dir.join("tracks"), u64::MAX).tracks(&clip)?;
    let track = Path::new(&tracks[0].path);
    let first = track_peaks(track)?;
    assert_eq!(std::fs::read(track.with_extension(PEAKS_EXTENSION))?, first);
    std::fs::remove_file(track)?;
    assert_eq!(track_peaks(track)?, first);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

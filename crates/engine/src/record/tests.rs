use std::os::windows::fs::OpenOptionsExt;

use super::*;
use crate::config::AudioCodec;
use crate::config::EngineConfig;
use crate::encode::SoundEncoder;
use crate::engine::Engine;

const AAC: Hns = Hns(213_333);
const DEAD_PID: u32 = u32::MAX - 1;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("palaclips-record-tests")
        .join(format!("{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn tone() -> Result<(MuxStream, Vec<AVPacket>)> {
    let mut encoder = SoundEncoder::open(AudioCodec::Aac, 48_000, 2, 192)?;
    let samples: Vec<f32> = (0..48_000 * 2 * 4)
        .map(|index| ((index / 2) as f32 * 0.05).sin() * 0.3)
        .collect();
    let mut packets = Vec::new();
    for chunk in samples.chunks(960) {
        encoder.encode(chunk, &mut |packet| {
            packets.push(packet);
            Ok(())
        })?;
    }
    let stream = MuxStream {
        codec_parameters: encoder.codec_parameters(),
        time_base: encoder.time_base(),
        frame_rate: None,
        title: Some("Mix".into()),
    };
    Ok((stream, packets))
}

fn packet_pts(packet: &AVPacket) -> Hns {
    Hns(packet.pts * HNS_PER_SECOND / 48_000)
}

fn writer(root: &Path, journal: Journal, stream: MuxStream) -> Result<Writer> {
    writer_with(root, journal, vec![stream])
}

fn writer_with(root: &Path, journal: Journal, specs: Vec<MuxStream>) -> Result<Writer> {
    let (events, _) = unbounded();
    let target = RecordTarget {
        root: root.to_path_buf(),
        game: "Test".into(),
        split: RecordSplit::Never,
        kind: RecordKind::Recording,
    };
    let layout = RecordLayout {
        time_bases: specs.iter().map(|spec| spec.time_base).collect(),
        specs,
        frame: AAC,
        audio_packet: AAC,
    };
    let current = Segment::open(&target, &layout, &journal, Hns::ZERO)?;
    Ok(Writer {
        splitter: Splitter::new(RecordSplit::Never, AAC, Hns::ZERO),
        target,
        layout,
        journal,
        current,
        previous: None,
        bytes: Arc::new(AtomicU64::new(0)),
        events,
        next_space_check: Hns::ZERO,
        warned_space: false,
    })
}

#[test]
fn audio_from_before_the_recording_start_is_not_written() -> Result<()> {
    let dir = scratch("early-audio");
    let journal = Journal::at(dir.join("recordings.txt"));
    let (stream, packets) = tone()?;
    let mut writer = writer_with(&dir, journal, vec![stream.clone(), stream])?;
    writer.current.start = Hns(AAC.0 * 10);
    let mut packets = packets.into_iter();
    let early = packets.next().expect("packet");
    writer.push(1, Hns(AAC.0 * 5), false, early)?;
    assert_eq!(writer.bytes.load(Ordering::Relaxed), 0);
    let on_time = packets.next().expect("packet");
    writer.push(1, Hns(AAC.0 * 10), false, on_time)?;
    assert!(writer.bytes.load(Ordering::Relaxed) > 0);
    writer.finish()?;
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn the_journal_lists_recordings_until_they_finish() {
    let dir = scratch("journal");
    let journal = Journal::at(dir.join("recordings.txt"));
    journal.add(&dir.join("a.mp4")).expect("add");
    journal.add(&dir.join("b.mp4")).expect("add");
    journal.remove(&dir.join("a.mp4")).expect("remove");
    assert_eq!(
        journal.entries().expect("entries"),
        [(std::process::id(), dir.join("b.mp4"))]
    );
    journal.remove(&dir.join("b.mp4")).expect("remove");
    assert!(!dir.join("recordings.txt").exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_journal_that_cannot_be_read_is_not_an_empty_one() {
    let dir = scratch("journal-unreadable");
    let journal = Journal::at(dir.join("recordings.txt"));
    assert!(journal.entries().expect("no journal yet").is_empty());
    std::fs::create_dir_all(dir.join("recordings.txt")).expect("block the journal");
    assert!(journal.entries().is_err());
    assert!(journal.add(&dir.join("a.mp4")).is_err());
    let (events, received) = unbounded();
    recover_interrupted(&journal, &events);
    let event = received.try_recv();
    assert!(
        matches!(&event, Ok(EngineEvent::Alert { text, .. }) if text.code == "recordings_unreadable"),
        "{event:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_finished_recording_is_kept_when_the_journal_cannot_be_updated() -> Result<()> {
    let dir = scratch("journal-stuck");
    let file = dir.join("recordings.txt");
    let (stream, packets) = tone()?;
    let mut writer = writer(&dir, Journal::at(file.clone()), stream)?;
    let (events, received) = unbounded();
    writer.events = events;
    for packet in packets {
        writer.push(0, packet_pts(&packet), true, packet)?;
    }
    std::fs::remove_file(&file)?;
    std::fs::create_dir(&file)?;
    writer.finish()?;
    let event = received.try_recv();
    assert!(
        matches!(event, Ok(EngineEvent::ClipSaved { .. })),
        "{event:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_finished_recording_leaves_a_journal_that_another_program_holds() {
    let dir = scratch("journal-held");
    let file = dir.join("recordings.txt");
    let journal = Journal::at(file.clone());
    let (finished, running) = (dir.join("finished.mp4"), dir.join("running.mp4"));
    journal.add(&finished).expect("add");
    journal.add(&running).expect("add");
    let held = std::fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&file)
        .expect("hold");
    assert!(journal.remove(&finished).is_err());
    let left = [(std::process::id(), running)];
    assert_eq!(journal.entries().expect("entries"), left);
    let written = || std::fs::read_to_string(&file).expect("journal");
    assert!(written().contains("finished.mp4"));

    drop(held);
    assert_eq!(journal.entries().expect("entries"), left);
    assert!(!written().contains("finished.mp4"));
    journal.add(&finished).expect("add again");
    assert_eq!(journal.entries().expect("entries").len(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_recording_that_cannot_be_recovered_is_announced_and_kept_for_later() {
    let dir = scratch("not-recovered");
    let journal = Journal::at(dir.join("recordings.txt"));
    let broken = dir.join("broken.mp4");
    std::fs::write(&broken, b"not a video").expect("write");
    let entries = [(DEAD_PID, broken), (DEAD_PID, dir.join("deleted.mp4"))];
    journal.write(&entries).expect("journal");
    let (events, received) = unbounded();
    recover_interrupted(&journal, &events);
    let alerts: Vec<EngineEvent> = received.try_iter().collect();
    assert!(
        matches!(alerts.as_slice(), [EngineEvent::Alert { text, .. }]
            if text.code == "recording_not_recovered" && text.params["name"] == "broken.mp4"),
        "{alerts:?}"
    );
    assert_eq!(journal.entries().expect("entries"), entries[..1]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn every_recording_that_cannot_be_recovered_is_named_in_one_alert() {
    let dir = scratch("several-not-recovered");
    let journal = Journal::at(dir.join("recordings.txt"));
    let entries = ["first.mp4", "second.mp4"].map(|name| (DEAD_PID, dir.join(name)));
    for (_, path) in &entries {
        std::fs::write(path, b"not a video").expect("write");
    }
    journal.write(&entries).expect("journal");
    let (events, received) = unbounded();
    recover_interrupted(&journal, &events);
    let alerts: Vec<EngineEvent> = received.try_iter().collect();
    assert!(
        matches!(alerts.as_slice(), [EngineEvent::Alert { text, .. }]
            if text.code == "recordings_not_recovered"
                && text.params["names"] == "first.mp4, second.mp4"),
        "{alerts:?}"
    );
    assert_eq!(journal.entries().expect("entries"), entries);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_recording_open_in_a_player_is_not_left_twice() -> Result<()> {
    let dir = scratch("recovery-open");
    let (stream, packets) = tone()?;
    let mut writer = writer(&dir, Journal::at(dir.join("recordings.txt")), stream)?;
    let video = writer.current.path.clone();
    for packet in packets {
        writer.push(0, packet_pts(&packet), true, packet)?;
    }
    writer.finish()?;
    let folder = video.parent().expect("folder");
    let files = || -> Vec<PathBuf> {
        let files = std::fs::read_dir(folder).expect("folder").flatten();
        files.map(|file| file.path()).collect()
    };
    let recorded = files();
    assert!(recorded.contains(&video), "{recorded:?}");
    let player = std::fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&video)?;
    assert!(finalize(&video).is_err());
    assert_eq!(files(), recorded);
    drop(player);
    finalize(&video)?;
    assert_eq!(files(), recorded);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_recording_on_an_absent_drive_is_not_taken_for_a_deleted_one() {
    let error = std::io::Error::from(std::io::ErrorKind::NotFound);
    let absent = (b'D'..=b'Z')
        .map(|letter| PathBuf::from(format!("{}:\\", letter as char)))
        .find(|drive| !drive.exists())
        .expect("free letter");
    assert!(!is_gone(&absent.join("Game").join("a.mp4"), &error));
    assert!(is_gone(&scratch("gone").join("a.mp4"), &error));
}

#[test]
fn the_engine_says_when_it_starts_with_a_journal_it_cannot_read() {
    let dir = scratch("journal-engine");
    let file = dir.join("recordings.txt");
    std::fs::create_dir(&file).expect("block the journal");
    let engine = Engine::start_with_journal(EngineConfig::default(), Some(Journal::at(file)))
        .expect("engine");
    let event = engine
        .events()
        .recv_timeout(std::time::Duration::from_secs(20));
    assert!(
        matches!(&event, Ok(EngineEvent::Alert { text, .. }) if text.code == "recordings_unreadable"),
        "{event:?}"
    );
    drop(engine);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_damaged_line_does_not_hide_the_other_recordings() {
    let dir = scratch("journal-damaged");
    let file = dir.join("recordings.txt");
    std::fs::write(&file, b"\0\xff\0\n42\tC:\\kept.mp4\n").expect("write");
    assert_eq!(
        Journal::at(file).entries().expect("entries"),
        [(42, PathBuf::from("C:\\kept.mp4"))]
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_full_disk_stops_the_recording_and_the_file_is_recovered_at_startup() -> Result<()> {
    let dir = scratch("disk-full");
    let journal = Journal::at(dir.join("recordings.txt"));
    let (stream, packets) = tone()?;
    let mut writer = writer(&dir, journal.clone(), stream)?;
    writer.current.writer.fail_after(30_000);
    let path = writer.current.path.clone();
    let mut stopped = None;
    for packet in packets {
        let pts = packet_pts(&packet);
        if let Err(error) = writer.push(0, pts, true, packet) {
            stopped = Some(error);
            break;
        }
    }
    assert!(
        matches!(stopped, Some(EngineError::DiskFull)),
        "{stopped:?}"
    );
    assert!(matches!(writer.finish(), Err(EngineError::DiskFull)));
    assert_eq!(journal.entries().expect("entries").len(), 1);
    journal.write(&[(DEAD_PID, path.clone())])?;
    let (events, received) = unbounded();
    recover_interrupted(&journal, &events);
    assert!(journal.entries()?.is_empty());
    let info = crate::library::probe_clip(&path)?;
    assert!(info.duration_secs > 0.5, "{}", info.duration_secs);
    let event = received.try_recv();
    assert!(
        matches!(&event, Ok(EngineEvent::Alert { text, .. }) if text.code == "recording_recovered"),
        "{event:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_recording_of_a_running_process_is_left_alone() {
    let dir = scratch("alive");
    let journal = Journal::at(dir.join("recordings.txt"));
    let file = dir.join("live.mp4");
    std::fs::write(&file, b"en cours").expect("write");
    journal.add(&file).expect("add");
    let (events, _) = unbounded();
    recover_interrupted(&journal, &events);
    assert_eq!(journal.entries().expect("entries").len(), 1);
    assert_eq!(std::fs::read(&file).expect("read"), b"en cours");
    std::fs::remove_dir_all(&dir).ok();
}

fn seconds(value: i64) -> Hns {
    Hns(value * HNS_PER_SECOND)
}

#[test]
fn a_recording_without_split_never_splits() {
    let splitter = Splitter::new(RecordSplit::Never, AAC, Hns::ZERO);
    assert!(!splitter.splits_at(0, seconds(36_000), true));
}

#[test]
fn a_duration_split_waits_for_the_next_video_keyframe() {
    let splitter = Splitter::new(RecordSplit::Duration { minutes: 1 }, AAC, Hns::ZERO);
    assert!(!splitter.splits_at(0, seconds(59), true));
    assert!(!splitter.splits_at(0, seconds(61), false));
    assert!(!splitter.splits_at(1, seconds(61), true));
    assert!(splitter.splits_at(0, seconds(61), true));
}

#[test]
fn a_size_split_counts_the_bytes_of_the_current_file() {
    let mut splitter = Splitter::new(RecordSplit::Size { megabytes: 100 }, AAC, Hns::ZERO);
    splitter.written(99_000_000);
    assert!(!splitter.splits_at(0, seconds(10), true));
    splitter.written(1_000_000);
    assert!(splitter.splits_at(0, seconds(10), true));
    splitter.begin(seconds(10), 2);
    assert!(!splitter.splits_at(0, seconds(11), true));
}

#[test]
fn late_audio_goes_to_the_file_it_belongs_to() {
    let mut splitter = Splitter::new(RecordSplit::Duration { minutes: 1 }, AAC, Hns::ZERO);
    splitter.begin(seconds(60), 2);
    assert_eq!(splitter.route(0, seconds(60)), Route::Current);
    assert_eq!(splitter.route(1, seconds(59)), Route::Previous);
    assert_eq!(splitter.route(1, seconds(60) - Hns(100_000)), Route::Both);
    assert_eq!(splitter.route(1, seconds(60)), Route::Current);
    assert!(!splitter.previous_done(seconds(60)));
    assert_eq!(splitter.route(2, seconds(60) + AAC), Route::Current);
    assert!(splitter.previous_done(seconds(60)));
    splitter.close_previous();
    assert_eq!(splitter.route(1, seconds(59)), Route::Current);
}

#[test]
fn a_silent_track_cannot_keep_the_previous_file_open() {
    let mut splitter = Splitter::new(RecordSplit::Duration { minutes: 1 }, AAC, Hns::ZERO);
    splitter.begin(seconds(60), 1);
    assert!(!splitter.previous_done(seconds(62)));
    assert!(splitter.previous_done(seconds(64)));
}

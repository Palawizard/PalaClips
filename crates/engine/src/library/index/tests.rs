use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;

use rsmpeg::avcodec::AVPacket;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, FILE_SHARE_READ, SetFileAttributesW,
};
use windows::core::HSTRING;

use super::*;
use crate::encode::AacEncoder;
use crate::mux::{Mp4Writer, MuxStream};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("palaclips-library-tests")
        .join(format!("{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write_clip(path: &Path, seconds: usize, age_days: u64) {
    std::fs::create_dir_all(path.parent().expect("dir")).expect("dir");
    let mut encoder = AacEncoder::open(48_000, 2, 192).expect("aac");
    let samples = vec![0.1f32; 48_000 * 2 * seconds];
    let mut packets: Vec<AVPacket> = Vec::new();
    for chunk in samples.chunks(960) {
        encoder
            .encode(chunk, &mut |packet| {
                packets.push(packet);
                Ok(())
            })
            .expect("encode");
    }
    let stream = MuxStream {
        codec_parameters: encoder.codec_parameters(),
        time_base: encoder.time_base(),
        frame_rate: None,
        title: Some("Mix".into()),
    };
    let mut writer = Mp4Writer::create(path, &[stream]).expect("writer");
    for packet in packets {
        writer.write(0, packet).expect("write");
    }
    writer.finish().expect("finish");
    let modified = std::time::SystemTime::now() - std::time::Duration::from_secs(age_days * 86_400);
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(modified))
        .expect("modified");
}

fn library(dir: &Path) -> Library {
    library_with(dir, None)
}

fn library_with(dir: &Path, journal: Option<Journal>) -> Library {
    Library::open(
        &dir.join("library.db"),
        dir.join("clips"),
        dir.join("thumbnails"),
        journal,
    )
    .expect("open")
}

fn over_quota(library: &Library, quota: u64) -> Vec<Clip> {
    library.plan_quota(quota).expect("plan").deleted
}

fn apply_quota(library: &Library, quota: u64) -> QuotaOutcome {
    let outcome = library.apply_quota(quota, 0).expect("apply");
    outcome.expect("agreed to")
}

fn names(clips: &[Clip]) -> Vec<&str> {
    clips.iter().map(|clip| clip.name.as_str()).collect()
}

#[test]
fn replays_and_recordings_are_told_apart_by_name() {
    assert_eq!(
        ClipKind::of("Fortnite_2026-10-18_12-00-00_replay"),
        ClipKind::Replay
    );
    assert_eq!(
        ClipKind::of("Fortnite_2026-10-18_12-00-00_replay_2"),
        ClipKind::Replay
    );
    assert_eq!(
        ClipKind::of("Fortnite_2026-10-18_12-00-00"),
        ClipKind::Recording
    );
    assert_eq!(
        ClipKind::of("Fortnite_2026-10-18_12-00-00_2"),
        ClipKind::Recording
    );
}

#[test]
fn sync_indexes_new_clips_forgets_vanished_ones_and_keeps_favorites() {
    let dir = scratch("sync");
    let clips = dir.join("clips");
    write_clip(&clips.join("Fortnite").join("Fortnite_a_replay.mp4"), 1, 2);
    write_clip(&clips.join("Bureau").join("Bureau_b.mp4"), 2, 1);
    let mut library = library(&dir);
    assert_eq!(
        library.sync().expect("sync"),
        SyncReport {
            indexed: 2,
            removed: 0
        }
    );
    let favorite = clips.join("Fortnite").join("Fortnite_a_replay.mp4");
    library.set_favorite(&favorite, true).expect("favorite");
    assert_eq!(
        library.sync().expect("sync"),
        SyncReport {
            indexed: 0,
            removed: 0
        }
    );
    std::fs::remove_file(clips.join("Bureau").join("Bureau_b.mp4")).expect("remove");
    assert_eq!(
        library.sync().expect("sync"),
        SyncReport {
            indexed: 0,
            removed: 1
        }
    );
    let all = library.query(&ClipQuery::default()).expect("query");
    assert_eq!(names(&all), ["Fortnite_a_replay"]);
    assert!(all[0].favorite);
    assert_eq!(all[0].game, "Fortnite");
    assert_eq!(all[0].kind, ClipKind::Replay);
    assert_eq!(all[0].tracks, ["Mix"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_recording_in_progress_is_neither_listed_nor_deleted() {
    let dir = scratch("in-progress");
    let clip = dir.join("clips").join("Jeu").join("Jeu_a.mp4");
    write_clip(&clip, 1, 1);
    let journal = Journal::at(dir.join("recordings.txt"));
    journal.add(&clip).expect("add");
    let mut library = library_with(&dir, Some(Journal::at(dir.join("recordings.txt"))));
    assert_eq!(library.sync().expect("sync"), SyncReport::default());
    let changed = library.apply_changes(std::slice::from_ref(&clip));
    assert_eq!(changed.expect("changes"), SyncReport::default());

    journal.remove(&clip).expect("remove");
    assert_eq!(library.sync().expect("sync").indexed, 1);
    assert_eq!(over_quota(&library, 0).len(), 1);
    journal.add(&clip).expect("add again");
    assert!(over_quota(&library, 0).is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clips_folder_out_of_reach_never_empties_the_library() {
    let dir = scratch("unreachable");
    let clips = dir.join("clips");
    let clip = clips.join("Jeu").join("Jeu_a.mp4");
    write_clip(&clip, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    library.set_favorite(&clip, true).expect("favorite");

    let away = dir.join("away");
    std::fs::rename(&clips, &away).expect("move away");
    std::fs::write(&clips, b"").expect("block the folder");
    assert!(library.sync().is_err());
    library
        .apply_changes(std::slice::from_ref(&clip))
        .expect("changes");
    assert!(library.contains(&clip).expect("contains"));

    std::fs::remove_file(&clips).expect("unblock");
    std::fs::rename(&away, &clips).expect("move back");
    library.sync().expect("sync again");
    let all = library.query(&ClipQuery::default()).expect("query");
    assert_eq!(names(&all), ["Jeu_a"]);
    assert!(all[0].favorite);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clips_folder_moved_away_and_back_keeps_its_favorites() {
    let dir = scratch("moved-away");
    let clips = dir.join("clips");
    let clip = clips.join("Jeu").join("Jeu_a.mp4");
    write_clip(&clip, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    library.set_favorite(&clip, true).expect("favorite");

    let away = dir.join("away");
    std::fs::rename(&clips, &away).expect("move away");
    assert!(library.sync().is_err());
    assert!(!clips.exists());
    let emptied = library.forget_missing([clip.as_path()].into_iter(), &Scan::default());
    assert!(emptied.is_err());

    std::fs::rename(&away, &clips).expect("move back");
    library.sync().expect("sync again");
    assert!(library.favorite(&clip).expect("favorite"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clips_folder_recreated_while_away_gives_its_favorites_back() {
    let dir = scratch("recreated");
    let clips = dir.join("clips");
    let clip = clips.join("Jeu").join("Jeu_a.mp4");
    write_clip(&clip, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    library.set_favorite(&clip, true).expect("favorite");
    library.set_mix(&clip, "{}").expect("mix");

    let away = dir.join("away");
    std::fs::rename(&clips, &away).expect("move away");
    write_clip(&clips.join("Jeu").join("Jeu_b.mp4"), 1, 0);
    library.sync().expect("sync without the old clips");
    let all = library.query(&ClipQuery::default()).expect("query");
    assert_eq!(names(&all), ["Jeu_b"]);

    std::fs::remove_dir_all(&clips).expect("remove");
    std::fs::rename(&away, &clips).expect("move back");
    library.sync().expect("sync again");
    assert!(library.favorite(&clip).expect("favorite"));
    assert_eq!(library.mix(&clip).expect("mix").as_deref(), Some("{}"));

    library.set_favorite(&clip, false).expect("unfavorite");
    write_clip(&clip, 2, 1);
    library.sync().expect("sync a changed clip");
    assert!(!library.favorite(&clip).expect("favorite"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_return_cut_halfway_does_not_lose_the_favorite() {
    let dir = scratch("return-cut");
    let clip = dir.join("clips").join("Jeu").join("Jeu_a.mp4");
    write_clip(&clip, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    library.set_favorite(&clip, true).expect("favorite");
    let away = dir.join("away.mp4");
    std::fs::rename(&clip, &away).expect("move away");
    library.sync().expect("sync without the clip");

    std::fs::rename(&away, &clip).expect("move back");
    library
        .conn
        .execute_batch(
            "CREATE TRIGGER cut BEFORE UPDATE ON clips BEGIN SELECT RAISE(ABORT, 'cut'); END;",
        )
        .expect("trigger");
    assert!(library.sync().is_err());
    library
        .conn
        .execute_batch("DROP TRIGGER cut;")
        .expect("drop");
    library.sync().expect("sync again");
    assert!(library.favorite(&clip).expect("favorite"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_deleted_on_purpose_leaves_no_favorite_to_a_new_one() {
    let dir = scratch("deleted-favorite");
    let clips = dir.join("clips").join("Jeu");
    let (deleted, renamed) = (clips.join("Jeu_a.mp4"), clips.join("Jeu_b.mp4"));
    write_clip(&deleted, 1, 1);
    write_clip(&renamed, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    for clip in [&deleted, &renamed] {
        library.set_favorite(clip, true).expect("favorite");
    }
    std::fs::remove_file(&deleted).expect("remove");
    library.forget_deleted(&deleted).expect("forget");
    std::fs::remove_file(&renamed).expect("remove");
    write_clip(&clips.join("Jeu_c.mp4"), 1, 1);
    library.sync().expect("sync");
    library
        .rename(&clips.join("Jeu_c.mp4"), "Jeu_b")
        .expect("rename");

    write_clip(&deleted, 2, 0);
    write_clip(&renamed, 2, 0);
    library.sync().expect("sync the new clips");
    for clip in [&deleted, &renamed] {
        assert!(library.contains(clip).expect("contains"));
        assert!(!library.favorite(clip).expect("favorite"));
    }
    std::fs::remove_dir_all(&dir).ok();
}

fn lock(folder: &Path) -> std::fs::File {
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(folder)
        .expect("lock")
}

#[test]
fn a_game_folder_that_cannot_be_read_keeps_its_clips() {
    let dir = scratch("locked-game");
    let clips = dir.join("clips");
    let clip = clips.join("Jeu").join("Jeu_a.mp4");
    write_clip(&clip, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    library.set_favorite(&clip, true).expect("favorite");

    let locked = lock(&clips.join("Jeu"));
    assert!(std::fs::read_dir(clips.join("Jeu")).is_err());
    assert_eq!(library.sync().expect("locked").removed, 0);
    drop(locked);

    library.sync().expect("sync again");
    assert!(library.favorite(&clip).expect("favorite"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn queries_filter_search_and_sort() {
    let dir = scratch("query");
    let clips = dir.join("clips");
    write_clip(
        &clips.join("Fortnite").join("Fortnite_old_replay.mp4"),
        1,
        3,
    );
    write_clip(&clips.join("Fortnite").join("Fortnite_long.mp4"), 3, 2);
    write_clip(
        &clips.join("Valorant").join("Valorant_new_replay.mp4"),
        2,
        1,
    );
    let mut library = library(&dir);
    library.sync().expect("sync");
    let by = |query: ClipQuery| {
        names(&library.query(&query).expect("query"))
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        by(ClipQuery::default()),
        [
            "Valorant_new_replay",
            "Fortnite_long",
            "Fortnite_old_replay"
        ]
    );
    assert_eq!(
        by(ClipQuery {
            game: Some("Fortnite".into()),
            sort: ClipSort::Oldest,
            ..ClipQuery::default()
        }),
        ["Fortnite_old_replay", "Fortnite_long"]
    );
    assert_eq!(
        by(ClipQuery {
            kind: Some(ClipKind::Recording),
            ..ClipQuery::default()
        }),
        ["Fortnite_long"]
    );
    assert_eq!(
        by(ClipQuery {
            search: Some("VALO".into()),
            ..ClipQuery::default()
        }),
        ["Valorant_new_replay"]
    );
    assert_eq!(
        by(ClipQuery {
            sort: ClipSort::Longest,
            limit: Some(1),
            ..ClipQuery::default()
        }),
        ["Fortnite_long"]
    );
    assert_eq!(library.games().expect("games"), ["Fortnite", "Valorant"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_is_found_by_its_path() {
    let dir = scratch("by-path");
    let clips = dir.join("clips");
    let path = clips.join("Fortnite").join("Fortnite_a_replay.mp4");
    write_clip(&path, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    let found = library.clip(&path).expect("clip").expect("indexed");
    assert_eq!(found.name, "Fortnite_a_replay");
    assert!(
        library
            .clip(&clips.join("absent.mp4"))
            .expect("clip")
            .is_none()
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_keeps_its_player_mix_through_a_rename_and_a_rescan() {
    let dir = scratch("mix");
    let clips = dir.join("clips");
    let original = clips.join("Fortnite").join("Fortnite_a_replay.mp4");
    write_clip(&original, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    assert_eq!(library.mix(&original).expect("mix"), None);
    library.set_mix(&original, "[1]").expect("set mix");
    let renamed = library.rename(&original, "Top 1").expect("rename");
    library.sync().expect("sync");
    assert_eq!(library.mix(&renamed).expect("mix").as_deref(), Some("[1]"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_library_from_before_a_column_gains_it() {
    let dir = scratch("old-schema");
    std::fs::create_dir_all(&dir).expect("dir");
    let db = dir.join("library.sqlite");
    Connection::open(&db)
        .and_then(|conn| {
            conn.execute_batch(
                "CREATE TABLE clips (path TEXT PRIMARY KEY, name TEXT NOT NULL, game TEXT NOT NULL,
                 kind TEXT NOT NULL, modified_ms INTEGER NOT NULL, size_bytes INTEGER NOT NULL,
                 duration_secs REAL NOT NULL, tracks TEXT NOT NULL, thumbnail TEXT,
                 favorite INTEGER NOT NULL DEFAULT 0);",
            )
        })
        .expect("old schema");
    let library = library(&dir);
    assert_eq!(library.mix(Path::new("absent.mp4")).expect("mix"), None);
    assert!(over_quota(&library, 0).is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_renamed_clip_keeps_its_favorite_and_refuses_taken_or_invalid_names() {
    let dir = scratch("rename");
    let clips = dir.join("clips");
    let original = clips.join("Fortnite").join("Fortnite_a_replay.mp4");
    write_clip(&original, 1, 1);
    write_clip(&clips.join("Fortnite").join("Fortnite_b.mp4"), 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    library.set_favorite(&original, true).expect("favorite");
    let renamed = library.rename(&original, "Top 1").expect("rename");
    assert!(renamed.exists() && !original.exists());
    assert!(library.favorite(&renamed).expect("favorite"));
    assert!(matches!(
        library.rename(&renamed, "Fortnite_b"),
        Err(EngineError::ClipNameTaken(_))
    ));
    assert!(matches!(
        library.rename(&renamed, "a:b"),
        Err(EngineError::InvalidName(..))
    ));
    assert_eq!(
        library.sync().expect("sync"),
        SyncReport {
            indexed: 0,
            removed: 0
        }
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_quota_deletes_the_oldest_clips_but_never_a_favorite() {
    let dir = scratch("quota");
    let clips = dir.join("clips");
    for (name, age) in [("a", 5), ("b", 4), ("c", 3), ("d", 2), ("e", 1)] {
        write_clip(
            &clips.join("Jeu").join(format!("Jeu_{name}_replay.mp4")),
            1,
            age,
        );
    }
    let mut library = library(&dir);
    library.sync().expect("sync");
    library
        .set_favorite(&clips.join("Jeu").join("Jeu_a_replay.mp4"), true)
        .expect("favorite");
    let size = library.query(&ClipQuery::default()).expect("query")[0].size_bytes;
    let quota = size * 3;
    assert_eq!(
        names(&over_quota(&library, quota)),
        ["Jeu_b_replay", "Jeu_c_replay"]
    );
    assert!(over_quota(&library, size * 10).is_empty());
    let outcome = apply_quota(&library, quota);
    assert_eq!(outcome.deleted.len(), 2);
    assert!(outcome.refused.is_empty());
    assert!(!clips.join("Jeu").join("Jeu_b_replay.mp4").exists());
    assert!(clips.join("Jeu").join("Jeu_a_replay.mp4").exists());
    assert!(library.plan_quota(0).expect("plan").total_bytes <= quota);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_deleted_or_renamed_on_disk_leaves_the_library_through_the_watcher() {
    let dir = scratch("watched");
    let clips = dir.join("clips");
    let first = clips.join("Jeu").join("Jeu_a_replay.mp4");
    let second = clips.join("Jeu").join("Jeu_b_replay.mp4");
    write_clip(&first, 1, 2);
    write_clip(&second, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    let (batches, received) = crossbeam_channel::unbounded();
    let _watch = crate::library::watch(&clips, move |paths| {
        batches.send(paths).ok();
    })
    .expect("watch");
    let next_batch = || {
        received
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("batch")
    };
    std::fs::remove_file(&first).expect("delete");
    let report = library.apply_changes(&next_batch()).expect("deleted");
    assert_eq!(report.removed, 1);
    let renamed = clips.join("Jeu").join("Moment.mp4");
    std::fs::rename(&second, &renamed).expect("rename");
    library.apply_changes(&next_batch()).expect("renamed");
    let all = library.query(&ClipQuery::default()).expect("query");
    assert_eq!(names(&all), ["Moment"]);
    assert!(!library.contains(&first).expect("contains"));
    assert!(!library.contains(&second).expect("contains"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_change_outside_the_clips_folder_is_ignored_and_a_folder_change_rescans() {
    let dir = scratch("changes");
    let clips = dir.join("clips");
    let mut library = library(&dir);
    write_clip(&clips.join("Jeu").join("Jeu_a.mp4"), 1, 1);
    let report = library
        .apply_changes(&[
            clips.join("Jeu").join("Jeu_a.mp4"),
            dir.join("ailleurs.mp4"),
        ])
        .expect("changes");
    assert_eq!(report.indexed, 1);
    std::fs::rename(clips.join("Jeu"), clips.join("Partie")).expect("rename folder");
    let report = library
        .apply_changes(&[clips.join("Partie")])
        .expect("rescan");
    assert_eq!(
        report,
        SyncReport {
            indexed: 1,
            removed: 1
        }
    );
    assert_eq!(library.games().expect("games"), ["Partie"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_quota_spares_new_clips_while_the_old_ones_are_away() {
    let dir = scratch("quota-away");
    let clips = dir.join("clips");
    for name in ["a", "b", "c"] {
        write_clip(&clips.join("Jeu").join(format!("Jeu_{name}.mp4")), 1, 5);
    }
    let mut library = library(&dir);
    library.sync().expect("sync");
    let size = library.query(&ClipQuery::default()).expect("query")[0].size_bytes;

    std::fs::rename(&clips, dir.join("away")).expect("move away");
    assert!(library.sync().is_err());
    assert_eq!(library.plan_quota(0).expect("plan").total_bytes, 0);
    let saved = clips.join("Jeu").join("Jeu_new.mp4");
    write_clip(&saved, 1, 9);
    library
        .apply_changes(std::slice::from_ref(&saved))
        .expect("changes");
    let outcome = apply_quota(&library, size * 3);
    assert!(outcome.deleted.is_empty());
    assert!(saved.exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_quota_tells_the_clips_windows_refuses_to_delete() {
    let dir = scratch("quota-locked");
    let clips = dir.join("clips").join("Jeu");
    let locked = clips.join("Jeu_a_replay.mp4");
    let free = clips.join("Jeu_b_replay.mp4");
    write_clip(&locked, 1, 2);
    write_clip(&free, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    let open = std::fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&locked)
        .expect("lock");
    let outcome = apply_quota(&library, 0);
    assert_eq!(names(&outcome.refused), ["Jeu_a_replay"]);
    assert_eq!(names(&outcome.deleted), ["Jeu_b_replay"]);
    assert!(locked.exists() && !free.exists());
    drop(open);
    let outcome = apply_quota(&library, 0);
    assert_eq!(names(&outcome.deleted), ["Jeu_a_replay"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_deleted_by_the_quota_is_told_even_when_the_index_refuses() {
    let dir = scratch("quota-index");
    let clip = dir.join("clips").join("Jeu").join("Jeu_a_replay.mp4");
    write_clip(&clip, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    library
        .conn
        .execute_batch("DROP TABLE missing_clips")
        .expect("break");
    let outcome = apply_quota(&library, 0);
    assert_eq!(names(&outcome.deleted), ["Jeu_a_replay"]);
    assert!(!clip.exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_quota_deletes_nothing_while_the_recordings_in_progress_are_unknown() {
    let dir = scratch("quota-journal");
    let clip = dir.join("clips").join("Jeu").join("Jeu_a_replay.mp4");
    write_clip(&clip, 1, 1);
    let journal = dir.join("recordings.txt");
    let mut library = library_with(&dir, Some(Journal::at(journal.clone())));
    library.sync().expect("sync");
    std::fs::create_dir_all(&journal).expect("block the journal");
    assert!(library.apply_quota(0, 0).is_err());
    assert!(clip.exists());
    std::fs::remove_dir_all(&dir).ok();
}

fn agreed_library(name: &str) -> (PathBuf, PathBuf, Library, u64) {
    let dir = scratch(name);
    let games = dir.join("clips").join("Jeu");
    write_clip(&games.join("Jeu_known_replay.mp4"), 1, 2);
    let mut library = library(&dir);
    library.sync().expect("sync");
    let agreed = library.plan_quota(0).expect("plan").counted_ms;
    (dir, games, library, agreed)
}

#[test]
fn a_quota_deletes_nothing_once_an_old_clip_nobody_counted_shows_up() {
    let (dir, games, mut library, agreed) = agreed_library("quota-uncounted");
    write_clip(&games.join("Jeu_unseen_replay.mp4"), 1, 1);
    library.sync().expect("sync");
    let lines = crate::test_log::logged(|| {
        assert!(library.apply_quota(0, agreed).expect("apply").is_none());
    });
    let [line] = &lines[..] else {
        panic!("{lines:?}");
    };
    assert!(line.contains("count=1") && line.contains("Jeu_unseen_replay.mp4"));
    assert!(!line.contains("Jeu_known_replay.mp4"), "{line}");
    let under = library.apply_quota(u64::MAX, agreed).expect("apply");
    assert!(under.expect("under the quota").deleted.is_empty());
    assert_eq!(std::fs::read_dir(&games).expect("folder").count(), 2);

    let plan = library.plan_quota(0).expect("plan");
    assert_eq!(plan.deleted.len(), 2);
    assert!(library.apply_quota(0, agreed).expect("apply").is_none());
    let outcome = library.apply_quota(0, plan.counted_ms).expect("apply");
    assert_eq!(outcome.expect("agreed to").deleted.len(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_still_being_copied_during_the_question_is_not_deleted_once_copied() {
    let (dir, games, mut library, _) = agreed_library("quota-copied");
    let source = dir.join("source.mp4");
    write_clip(&source, 1, 1);
    let whole = std::fs::read(&source).expect("read");
    let copied = games.join("Jeu_copied_replay.mp4");
    std::fs::write(&copied, &whole[..whole.len() / 2]).expect("half");
    library.sync().expect("sync");
    let plan = library.plan_quota(0).expect("plan");
    assert_eq!(names(&plan.deleted), ["Jeu_known_replay"]);

    std::fs::copy(&source, &copied).expect("copy");
    library.sync().expect("sync");
    let applied = library.apply_quota(0, plan.counted_ms).expect("apply");
    assert!(applied.is_none());
    assert!(copied.exists() && games.join("Jeu_known_replay.mp4").exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_quota_goes_on_with_the_clips_saved_since() {
    let (dir, games, mut library, agreed) = agreed_library("quota-since");
    write_clip(&games.join("Jeu_new_replay.mp4"), 1, 0);
    library.sync().expect("sync");
    let outcome = library.apply_quota(0, agreed).expect("apply");
    assert_eq!(outcome.expect("agreed to").deleted.len(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_quota_can_be_agreed_to_again_after_the_clock_went_back() {
    let (dir, _, library, _) = agreed_library("quota-clock");
    library
        .conn
        .execute("UPDATE clips SET counted_ms = counted_ms + 7200000", [])
        .expect("counted two hours ahead");
    let plan = library.plan_quota(0).expect("plan");
    let outcome = library.apply_quota(0, plan.counted_ms).expect("apply");
    assert_eq!(outcome.expect("agreed to").deleted.len(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_renamed_in_the_explorer_is_still_counted() {
    let (dir, games, mut library, agreed) = agreed_library("quota-renamed");
    let old = games.join("Jeu_known_replay.mp4");
    let new = games.join("Jeu_other_replay.mp4");
    std::fs::rename(&old, &new).expect("rename");
    library.apply_changes(&[old, new.clone()]).expect("changes");
    let last = games.join("Jeu_last_replay.mp4");
    std::fs::rename(&new, &last).expect("rename again");
    library.sync().expect("sync");
    let outcome = library.apply_quota(0, agreed).expect("apply");
    assert_eq!(
        names(&outcome.expect("agreed to").deleted),
        ["Jeu_last_replay"]
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_away_during_the_last_question_is_no_longer_counted() {
    let (dir, games, mut library, _) = agreed_library("quota-back");
    write_clip(&games.join("Jeu_other_replay.mp4"), 1, 1);
    library.sync().expect("sync");
    let clip = games.join("Jeu_known_replay.mp4");
    let away = dir.join("away.mp4");
    std::fs::rename(&clip, &away).expect("move away");
    let plan = library.plan_quota(0).expect("plan");
    assert_eq!(names(&plan.deleted), ["Jeu_other_replay"]);
    std::fs::rename(&away, &clip).expect("move back");
    let applied = library.apply_quota(0, plan.counted_ms).expect("apply");
    assert!(applied.is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_replaced_by_an_older_one_is_no_longer_counted() {
    let (dir, games, mut library, agreed) = agreed_library("quota-replaced");
    write_clip(&games.join("Jeu_known_replay.mp4"), 2, 9);
    library.sync().expect("sync");
    assert!(library.apply_quota(0, agreed).expect("apply").is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_folder_that_windows_protects_does_not_stop_a_quota_on_a_whole_drive() {
    let dir = scratch("drive-root");
    let clips = dir.join("clips");
    let protected = clips.join("System Volume Information");
    write_clip(&clips.join("Jeu_a.mp4"), 1, 5);
    std::fs::create_dir_all(&protected).expect("dir");
    // SAFETY: the path outlives the call.
    unsafe {
        SetFileAttributesW(
            &HSTRING::from(protected.as_path()),
            FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM,
        )
    }
    .expect("attributes");
    let mut library = library(&dir);
    let locked = lock(&protected);
    assert_eq!(library.sync_whole(false).expect("sync").indexed, 1);
    drop(locked);
    std::fs::remove_dir_all(&dir).ok();
}

fn refusal(library: &mut Library, may_be_new: bool) -> &'static str {
    let refused = library.sync_whole(may_be_new).expect_err("unreadable");
    refused.localized().code
}

#[test]
fn a_folder_that_cannot_be_read_whole_refuses_a_quota() {
    let dir = scratch("out-of-reach");
    let clips = dir.join("clips");
    let game = clips.join("Jeu");
    write_clip(&game.join("Jeu_a.mp4"), 1, 5);
    let mut library = library(&dir);
    library.sync().expect("sync");

    let locked = lock(&game);
    assert_eq!(refusal(&mut library, false), "clips_folder_unreachable");
    drop(locked);
    library.sync_whole(false).expect("readable");

    std::fs::rename(&clips, dir.join("away")).expect("move away");
    for may_be_new in [false, true] {
        let refused = refusal(&mut library, may_be_new);
        assert_eq!(refused, "clips_folder_unreachable");
    }
    std::fs::remove_dir_all(&dir).ok();
}

struct Denied(PathBuf);

impl Denied {
    fn listing(folder: &Path) -> Self {
        Self::icacls(folder, ["/deny", "*S-1-1-0:(RD)"]);
        let refused = std::fs::read_dir(folder).expect_err("denied");
        assert_eq!(refused.kind(), ErrorKind::PermissionDenied);
        Self(folder.to_path_buf())
    }

    fn icacls(folder: &Path, change: [&str; 2]) {
        let done = std::process::Command::new("icacls")
            .arg(folder)
            .args(change)
            .output();
        assert!(done.expect("icacls").status.success());
    }
}

impl Drop for Denied {
    fn drop(&mut self) {
        Self::icacls(&self.0, ["/remove:d", "*S-1-1-0"]);
    }
}

#[test]
fn a_folder_of_a_drive_without_a_right_to_read_it_only_stops_a_quota_over_known_clips() {
    let dir = scratch("drive-rights");
    let clips = dir.join("clips");
    let (game, windows_apps) = (clips.join("Jeu"), clips.join("WindowsApps"));
    write_clip(&game.join("Jeu_a.mp4"), 1, 5);
    std::fs::create_dir_all(&windows_apps).expect("dir");
    let library = library(&dir);
    let follow = |is_a_drive| {
        let scan = Scan::read_all(&clips, is_a_drive).expect("root");
        library.follow_whole(&scan).map(|report| report.indexed)
    };

    let denied = Denied::listing(&windows_apps);
    assert!(follow(false).is_err(), "not at the root of a drive");
    assert_eq!(follow(true).expect("a drive"), 1);
    let hidden = Denied::listing(&game);
    assert!(follow(true).is_err(), "a known clip is in there");
    drop(hidden);
    assert_eq!(follow(true).expect("readable again"), 0);
    drop(denied);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_clip_still_being_written_or_locked_refuses_a_quota_and_a_damaged_one_does_not() {
    let dir = scratch("not-a-clip-yet");
    let clips = dir.join("clips");
    let (copy, damaged) = (clips.join("copy.mp4"), clips.join("damaged.mp4"));
    write_clip(&copy, 1, 5);
    let whole = std::fs::read(&copy).expect("read");
    std::fs::write(&damaged, &whole[..whole.len() / 2]).expect("damaged");
    let mut library = library(&dir);
    let opened = |write, shared| {
        let mut options = File::options();
        options.read(true).write(write).share_mode(shared);
        options.open(&copy).expect("open")
    };

    let busy = crate::events::Localized::new("clip_busy").with("name", "copy.mp4");
    let mut stops_a_quota = || {
        let refused = library.sync_whole(false).expect_err("busy");
        assert_eq!(refused.localized(), busy);
    };
    let copying = opened(true, FILE_SHARE_READ.0);
    assert!(probe_clip(&copy).is_ok(), "FFmpeg reads what is there");
    stops_a_quota();
    copying.set_len(whole.len() as u64 / 2).expect("cut");
    assert!(probe_clip(&copy).is_err());
    stops_a_quota();
    drop(copying);
    std::fs::write(&copy, &whole).expect("copied");
    let locked = opened(false, 0);
    stops_a_quota();
    drop(locked);

    assert_eq!(library.sync_whole(false).expect("copied").indexed, 1);
    assert!(damaged.exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_missing_folder_without_known_clips_is_only_new_on_a_disk_that_is_there() {
    let dir = scratch("never-seen");
    let mut library = library(&dir);
    assert_eq!(refusal(&mut library, false), "clips_folder_unreachable");
    assert!(library.sync_whole(true).is_ok());
    library.set_root(dir.join("unplugged").join("clips"));
    assert_eq!(refusal(&mut library, true), "clips_folder_unreachable");
    std::fs::remove_dir_all(&dir).ok();
}

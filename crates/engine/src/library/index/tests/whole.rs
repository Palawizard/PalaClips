use std::fs::File;

use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, FILE_SHARE_READ, SetFileAttributesW,
};
use windows::core::HSTRING;

use super::*;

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
    let refused = library.sync_whole(false).expect_err("unreadable");
    let game = game.display().to_string();
    let unreadable = crate::events::Localized::new("clips_unreadable").with("path", game);
    assert_eq!(refused.localized(), unreadable);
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
fn a_quota_waits_for_the_copy_of_a_clip_but_not_for_a_recording() {
    let (dir, games, _, agreed) = agreed_library("quota-copying");
    let recordings = dir.join("recordings.txt");
    let library = library_with(&dir, Some(Journal::at(recordings.clone())));
    let written = games.join("Jeu_written.mp4");
    let _writing = File::create(&written).expect("create");
    let apply = || {
        library
            .apply_quota(0, agreed)
            .expect("apply")
            .expect("agreed")
    };
    assert!(
        apply().deleted.is_empty(),
        "its size and date are not known"
    );
    Journal::at(recordings).add(&written).expect("add");
    assert_eq!(names(&apply().deleted), ["Jeu_known_replay"]);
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

#[test]
fn a_clip_without_a_right_to_read_it_is_not_said_to_be_copied() {
    let dir = scratch("clip-rights");
    let clip = dir.join("clips").join("denied.mp4");
    write_clip(&clip, 1, 5);
    let mut library = library(&dir);
    Denied::icacls(&clip, ["/deny", "*S-1-1-0:(RD)"]);
    let denied = Denied(clip);
    assert_eq!(refusal(&mut library, false), "clips_unreadable");
    drop(denied);
    assert_eq!(library.sync_whole(false).expect("readable").indexed, 1);
    std::fs::remove_dir_all(&dir).ok();
}

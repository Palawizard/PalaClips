use std::fs::OpenOptions;

use super::*;

const SHARE_READ_AND_WRITE: u32 = 3;

struct Replaced {
    library: Library,
    clip: PathBuf,
    extract: PathBuf,
    aside: PathBuf,
}

impl Replaced {
    fn new(name: &str) -> Self {
        let dir = scratch(name);
        let folder = dir.join("clips").join("Fortnite");
        let (clip, extract) = (folder.join("clip.mp4"), folder.join("clip_extract.mp4"));
        write_clip(&clip, 3, 30);
        write_clip(&extract, 1, 0);
        let mut library = library(&dir);
        library.sync().expect("sync");
        library.set_favorite(&clip, true).expect("favorite");
        library.set_mix(&clip, "{}").expect("mix");
        Self {
            library,
            aside: folder.join("clip_original.mp4"),
            clip,
            extract,
        }
    }

    fn replace(&self, keeps_mix: bool, recycle: impl Fn(&Path) -> Result<()>) -> Result<()> {
        let (clip, extract, aside) = (&self.clip, &self.extract, &self.aside);
        self.library
            .replace(clip, extract, aside, keeps_mix, recycle)
            .map_err(|refused| {
                let extract_moved = !extract.exists() && clip.exists();
                assert_eq!(refused.in_place, extract_moved, "{:?}", refused.error);
                refused.error
            })
    }

    fn files(&self) -> Vec<Option<(u64, std::time::SystemTime)>> {
        let state = |path: &PathBuf| {
            let metadata = std::fs::metadata(path).ok()?;
            Some((metadata.len(), metadata.modified().expect("date")))
        };
        [&self.clip, &self.extract, &self.aside]
            .into_iter()
            .map(state)
            .collect()
    }

    fn stays_whole(&self, before: &[Option<(u64, std::time::SystemTime)>]) {
        assert_eq!(self.files(), before);
        let clip = self.library.clip(&self.clip).expect("read").expect("clip");
        assert!(clip.favorite && clip.duration_secs > 2.0);
        assert!(self.library.contains(&self.extract).expect("extract"));
    }
}

fn hold(path: &Path) -> std::fs::File {
    let mut options = OpenOptions::new();
    options.read(true).share_mode(SHARE_READ_AND_WRITE);
    options.open(path).expect("held")
}

#[test]
fn an_extract_takes_the_name_the_date_and_the_favorite_of_its_clip() {
    let test = Replaced::new("replace");
    let agreed = test.library.plan_quota(u64::MAX).expect("plan").counted_ms + 1;
    let before = test.library.clip(&test.clip).expect("read").expect("clip");
    let binned = std::cell::RefCell::new(Vec::new());
    test.replace(true, |path| {
        binned.borrow_mut().push(path.to_path_buf());
        Ok(std::fs::remove_file(path)?)
    })
    .expect("replaced");

    let after = test.library.clip(&test.clip).expect("read").expect("clip");
    assert_eq!(binned.into_inner(), std::slice::from_ref(&test.aside));
    assert_eq!(after.modified_ms, before.modified_ms);
    assert!(after.favorite && after.duration_secs < 2.0);
    assert!(after.size_bytes < before.size_bytes);
    assert_eq!(
        test.library.mix(&test.clip).expect("mix").as_deref(),
        Some("{}")
    );
    assert!(!test.extract.exists());
    assert!(!test.library.contains(&test.extract).expect("extract"));
    let quota = test.library.apply_quota(0, agreed).expect("quota");
    assert!(quota.is_some(), "the clip was counted before");
}

#[test]
fn a_mix_of_other_tracks_does_not_stay_on_the_extract() {
    let test = Replaced::new("replace-mix");
    test.replace(false, |path| Ok(std::fs::remove_file(path)?))
        .expect("replaced");
    assert_eq!(test.library.mix(&test.clip).expect("mix"), None);
}

#[test]
fn a_clip_the_recycle_bin_refuses_comes_back_as_it_was() {
    let test = Replaced::new("replace-no-bin");
    let before = test.files();
    let refused = test.replace(true, |_| Err(EngineError::NoRecycleBin));
    assert!(matches!(refused, Err(EngineError::NoRecycleBin)));
    test.stays_whole(&before);
}

#[test]
fn nothing_moves_while_another_program_holds_the_clip_or_the_extract() {
    let test = Replaced::new("replace-held");
    let before = test.files();
    for held in [&test.clip, &test.extract] {
        let holding = hold(held);
        let refused = test.replace(true, |_| panic!("nothing to recycle"));
        let Err(EngineError::ClipBusy(name)) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(held.file_name(), Some(name.as_ref()));
        drop(holding);
        test.stays_whole(&before);
    }
}

#[test]
fn a_clip_that_is_gone_is_not_replaced() {
    let test = Replaced::new("replace-gone");
    std::fs::remove_file(&test.clip).expect("removed");
    let refused = test.replace(true, |_| panic!("nothing to recycle"));
    assert!(matches!(refused, Err(EngineError::FileMissing)));
    assert!(test.extract.exists() && !test.clip.exists());
}

#[test]
fn a_file_held_for_a_moment_does_not_stop_the_original_from_coming_back() {
    let test = Replaced::new("replace-back-late");
    let before = test.files();
    let refused = test.replace(true, |_| {
        let holding = hold(&test.clip);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(holding);
        });
        Err(EngineError::NoRecycleBin)
    });
    assert!(matches!(refused, Err(EngineError::NoRecycleBin)));
    test.stays_whole(&before);
}

#[test]
fn an_original_that_can_not_come_back_never_falls_on_the_extract() {
    let test = Replaced::new("replace-stuck");
    let [clip, extract, _] = test.files()[..] else {
        panic!("three files");
    };
    let holding = std::cell::RefCell::new(None);
    let refused = test.replace(true, |_| {
        holding.replace(Some(hold(&test.clip)));
        Err(EngineError::NoRecycleBin)
    });
    let Err(EngineError::OriginalAside(name)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(name, "clip_original.mp4");
    let size = |file: Option<(u64, _)>| file.map(|(size, _)| size);
    let after: Vec<_> = test.files().into_iter().map(size).collect();
    assert_eq!(after, [size(extract), None, size(clip)]);
}

#[test]
fn an_original_stuck_under_its_other_name_leaves_the_extract_as_it_was() {
    let test = Replaced::new("replace-stuck-aside");
    let [clip, extract, _] = test.files()[..] else {
        panic!("three files");
    };
    let holding = std::cell::RefCell::new(None);
    let refused = test.replace(true, |aside| {
        holding.replace(Some(hold(aside)));
        Err(EngineError::NoRecycleBin)
    });
    assert!(
        matches!(refused, Err(EngineError::OriginalAside(_))),
        "{refused:?}"
    );
    assert_eq!(test.files(), [None, extract, clip]);
}

#[test]
fn a_disk_unplugged_meanwhile_does_not_count_as_a_replacement() {
    let test = Replaced::new("replace-unplugged");
    let folder = test.clip.parent().expect("folder");
    let away = folder.with_file_name("away");
    let refused = test.replace(true, |_| Ok(std::fs::rename(folder, &away)?));
    assert!(
        matches!(refused, Err(EngineError::OriginalAside(_))),
        "{refused:?}"
    );
    assert!(away.join("clip_original.mp4").exists());
}

#[test]
fn only_a_file_that_is_gone_counts_as_recycled() {
    let test = Replaced::new("replace-gone-anyway");
    let before = test.files();
    let refused = test.replace(true, |_| Ok(()));
    assert!(matches!(refused, Err(EngineError::NoRecycleBin)));
    test.stays_whole(&before);
    let gone = test.replace(true, |path| {
        std::fs::remove_file(path)?;
        Err(EngineError::NotRecycled("code 5".into()))
    });
    assert!(
        matches!(gone, Err(EngineError::OriginalMaybeLost)),
        "{gone:?}"
    );
    assert!(test.clip.exists() && !test.extract.exists());
    let clip = test.library.clip(&test.clip).expect("read").expect("clip");
    assert!(clip.duration_secs < 2.0, "read again");
}

#[test]
fn the_other_name_of_the_original_leaves_the_library_with_it() {
    let test = Replaced::new("replace-forgotten");
    test.replace(true, |_| Err(EngineError::NoRecycleBin))
        .expect_err("refused");
    assert!(!test.library.contains(&test.aside).expect("read"));
    test.replace(true, |path| Ok(std::fs::remove_file(path)?))
        .expect("replaced");
    assert!(!test.library.contains(&test.aside).expect("read"));
    let left = test.library.query(&ClipQuery::default()).expect("clips");
    assert_eq!(left.len(), 1);
}

#[test]
fn a_file_the_app_said_it_kept_is_not_taken_by_the_quota() {
    let mut test = Replaced::new("replace-spared");
    test.library.set_favorite(&test.clip, false).expect("star");
    test.library.spare(test.clip.clone());
    let plan = test.library.plan_quota(0).expect("plan");
    let deleted: Vec<_> = plan.deleted.iter().map(|clip| clip.path.clone()).collect();
    assert_eq!(deleted, [key(&test.extract)]);
}

#[test]
fn the_picture_of_the_original_does_not_stay_on_the_extract() {
    let test = Replaced::new("replace-picture");
    let picture = paths::thumbnail_in(&test.library.thumbnails, &test.clip);
    std::fs::create_dir_all(picture.parent().expect("dir")).expect("dir");
    std::fs::write(&picture, b"original").expect("picture");
    test.replace(true, |path| Ok(std::fs::remove_file(path)?))
        .expect("replaced");
    assert_ne!(
        std::fs::read(&picture).ok().as_deref(),
        Some(&b"original"[..])
    );
}

// What a power cut leaves after the first move, then after the second one.
#[test]
fn a_replacement_that_nothing_finished_leaves_the_original_whole_and_listed() {
    for moves in [1, 2] {
        let mut test = Replaced::new(&format!("replace-cut-{moves}"));
        let original = std::fs::read(&test.clip).expect("clip");
        let (clip, aside) = (&test.clip, &test.aside);
        test.library.know_aside(clip, aside).expect("known");
        std::fs::rename(clip, aside).expect("first move");
        if moves == 2 {
            std::fs::rename(&test.extract, &test.clip).expect("second move");
        }
        test.library.sync().expect("sync");
        assert_eq!(std::fs::read(&test.aside).expect("original"), original);
        let kept = test.library.clip(&test.aside).expect("read");
        let kept = kept.expect("listed");
        assert!(kept.favorite && kept.duration_secs > 2.0, "after {moves}");
        let listed = test.library.query(&ClipQuery::default()).expect("clips");
        assert_eq!(listed.len(), 2, "after {moves}");
    }
}

#[test]
fn the_original_is_whole_and_known_under_its_other_name_before_it_is_recycled() {
    let test = Replaced::new("replace-order");
    let [clip, extract] =
        [&test.clip, &test.extract].map(|path| std::fs::read(path).expect("file"));
    test.replace(true, |aside| {
        assert_eq!(std::fs::read(aside)?, clip);
        assert_eq!(std::fs::read(&test.clip)?, extract);
        assert!(!test.extract.exists());
        assert!(test.library.clip(aside)?.expect("known").favorite);
        Ok(std::fs::remove_file(aside)?)
    })
    .expect("replaced");
}

#[test]
fn an_original_left_aside_was_counted_by_the_quota_under_its_own_name() {
    let mut test = Replaced::new("replace-aside-counted");
    test.library.set_favorite(&test.clip, false).expect("star");
    let agreed = test.library.plan_quota(u64::MAX).expect("plan").counted_ms + 1;
    let holding = std::cell::RefCell::new(None);
    let refused = test.replace(true, |_| {
        holding.replace(Some(hold(&test.clip)));
        Err(EngineError::NoRecycleBin)
    });
    assert!(matches!(refused, Err(EngineError::OriginalAside(_))));
    drop(holding);
    test.library.sync().expect("sync");
    let quota = test.library.apply_quota(1, agreed).expect("quota");
    assert!(quota.is_some(), "the original was counted before");
}

#[test]
fn a_file_the_app_said_it_kept_is_still_kept_under_a_new_name() {
    let mut test = Replaced::new("replace-spared-renamed");
    test.library.set_favorite(&test.clip, false).expect("star");
    test.library.spare(test.clip.clone());
    test.library.rename(&test.clip, "Top 1").expect("renamed");
    let plan = test.library.plan_quota(0).expect("plan");
    let deleted: Vec<_> = plan.deleted.iter().map(|clip| clip.path.clone()).collect();
    assert_eq!(deleted, [key(&test.extract)]);
}

#[test]
fn a_clip_open_elsewhere_is_not_renamed_and_the_reason_names_it() {
    let dir = scratch("rename-held");
    let clip = dir.join("clips").join("held.mp4");
    write_clip(&clip, 1, 1);
    let mut library = library(&dir);
    library.sync().expect("sync");
    let holding = hold(&clip);
    let refused = library.rename(&clip, "other");
    drop(holding);
    assert!(matches!(refused, Err(EngineError::ClipBusy(name)) if name == "held.mp4"));
    assert!(clip.exists());
    library.rename(&clip, "other").expect("renamed");
}

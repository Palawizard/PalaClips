use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;

use crate::error::Result;
use crate::paths;

const SEGMENT_EXTENSION: &str = "seg";
const SEGMENT_DIGITS: usize = 8;
const PLACES: u32 = 100;

// A numbered folder of its own for each buffer: a clip still being written, another session of
// Windows or another computer keeps its segments.
#[derive(Debug)]
pub(super) struct Place {
    dir: PathBuf,
    _lock: File,
}

impl Place {
    pub(super) fn take(root: &Path) -> Result<Self> {
        paths::check_writable(root)?;
        // Version 2.0 wrote its segments here.
        remove_segments(root);
        for number in fs::read_dir(root)?.flatten().filter_map(number_of) {
            if let Ok(left) = Self::open(root, number) {
                remove_segments(&left.dir);
            }
        }
        let mut number = 0;
        let place = loop {
            match Self::open(root, number) {
                Ok(place) => break place,
                Err(_) if number < PLACES => number += 1,
                Err(error) => return Err(error.into()),
            }
        };
        fs::create_dir_all(&place.dir)?;
        Ok(place)
    }

    fn open(root: &Path, number: u32) -> io::Result<Self> {
        // Windows removes the lock when its owner ends, even in a crash.
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(root.join(format!("{number}.lock")))?;
        Ok(Self {
            dir: root.join(number.to_string()),
            _lock: lock,
        })
    }

    pub(super) fn segment(&self, id: u64) -> PathBuf {
        let name = format!("{id:0SEGMENT_DIGITS$}.{SEGMENT_EXTENSION}");
        self.dir.join(name)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // Refused when a file of the user is in it.
        fs::remove_dir(&self.dir).ok();
    }
}

pub(super) fn remove_segment(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        tracing::warn!(%error, path = %path.display(), "replay segment not deleted");
    }
}

fn number_of(entry: fs::DirEntry) -> Option<u32> {
    let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
    let name = entry.file_name();
    let number = name.to_str()?.parse::<u32>().ok()?;
    (is_dir && *number.to_string() == *name).then_some(number)
}

fn remove_segments(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if is_a_segment(&entry.file_name().to_string_lossy()) {
            remove_segment(&entry.path());
        }
    }
}

fn is_a_segment(name: &str) -> bool {
    name.strip_suffix(SEGMENT_EXTENSION)
        .and_then(|name| name.strip_suffix('.'))
        .is_some_and(|id| id.len() >= SEGMENT_DIGITS && id.bytes().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let name = format!("palaclips-place-{name}-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::remove_dir_all(&root).ok();
        fs::create_dir_all(&root).expect("root");
        root
    }

    #[test]
    fn what_a_crash_left_is_deleted_and_nothing_else() {
        let root = root("crash");
        let old = root.join("3");
        let kept = ["notes.seg", "1234567.seg", "00000000.seg.bak"];
        let named = root.join("03");
        for dir in [&root, &old, &named] {
            fs::create_dir_all(dir).expect("dir");
            for name in kept.iter().chain(&["00000000.seg", "123456789.seg"]) {
                fs::write(dir.join(name), "bytes").expect("file");
            }
        }
        fs::create_dir(root.join("7")).expect("dir");
        drop(Place::take(&root).expect("place"));
        for dir in [&root, &old] {
            assert!(kept.iter().all(|name| dir.join(name).exists()));
            assert!(!dir.join("00000000.seg").exists() && !dir.join("123456789.seg").exists());
        }
        assert!(named.join("00000000.seg").exists(), "a folder of the user");
        assert!(!root.join("7").exists() && !root.join("0").exists());
        assert!(!root.join("0.lock").exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn two_buffers_in_the_same_folder_never_share_a_segment() {
        let root = root("shared");
        let first = Place::take(&root).expect("first");
        fs::write(first.segment(0), "first").expect("segment");
        let second = Place::take(&root).expect("second");
        assert_ne!(first.segment(0), second.segment(0));
        assert_eq!(fs::read(first.segment(0)).expect("kept"), b"first");
        remove_segment(&first.segment(0));
        drop((first, second));
        assert_eq!(fs::read_dir(&root).expect("root").count(), 0);
        fs::remove_dir_all(root).ok();
    }
}

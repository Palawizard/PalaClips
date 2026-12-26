use std::path::{Component, Path, PathBuf, Prefix};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::core::HSTRING;

use crate::decode::open_input;
use crate::error::{EngineError, Result};
use crate::paths;

mod compress;
mod compress_audio;
mod drag;
mod export;
mod index;
mod join;
mod losses;
mod media;
mod mixer;
mod peaks;
mod recycle;
#[cfg(test)]
mod sound_codec_tests;
mod sounds;
mod streams;
#[cfg(test)]
mod test_clips;
mod watch;

pub use compress::{
    CompressCodec, CompressPlan, CompressProgress, CompressRequest, CompressResult, MIN_VIDEO_KBPS,
    Quality, SourceInfo, compress, compressed_name, plan as plan_compression, probe_source,
};
pub use compress_audio::AudioSelection;
pub use drag::drag_files;
pub use export::{ExportRequest, MIN_EXPORT_SECS, export_clip, free_path, partial_path};
pub use index::{
    Clip, ClipKind, ClipQuery, ClipSort, Library, NotReplaced, QuotaOutcome, QuotaPlan, SyncReport,
    delete_for_good, log_unseen,
};
pub use join::{JoinRequest, check_join, join_clips};
pub use losses::Losses;
pub use media::{copy_files_to_clipboard, thumbnail_from_file};
pub use peaks::{PEAKS_PER_SEC, clip_peaks};
pub use recycle::recycle_or_refuse;
pub use streams::UNKNOWN_FPS;
pub(crate) use streams::{Stream, Streams};
#[cfg(test)]
pub(crate) use test_clips::{
    Container, Source, first_luma, image_count, scratch, scratch_dir, write_source,
};
pub use watch::{LibraryWatch, watch};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClipInfo {
    pub duration_secs: f64,
    pub fps: f64,
    pub tracks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClipSummary {
    pub path: String,
    pub game: String,
    pub modified_ms: u64,
    pub size_bytes: u64,
    pub duration_secs: f64,
    pub tracks: Vec<String>,
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DiskSpace {
    pub free_bytes: u64,
    pub total_bytes: u64,
}

// How far from the edges of a file a cut still means the whole of it.
pub const WHOLE_SLACK_SECS: f64 = 0.05;
// Two times this close are those of the same image: files round their dates.
pub const SAME_IMAGE_SECS: f64 = 0.000_5;

pub fn probe_clip(path: &Path) -> Result<ClipInfo> {
    let streams = Streams::of(&open_input(path)?);
    Ok(ClipInfo {
        duration_secs: streams.duration_secs,
        fps: streams.fps().unwrap_or(0.0),
        tracks: streams.titles(),
    })
}

pub fn recent_clips(root: &Path, limit: usize) -> Result<Vec<ClipSummary>> {
    let mut clips: Vec<(u64, PathBuf, u64)> = Vec::new();
    let entries = match std::fs::read_dir(root) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let dirs = std::iter::once(root.to_path_buf()).chain(
        entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path()),
    );
    for dir in dirs {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                tracing::warn!(%error, dir = %dir.display(), "a clip folder can not be read");
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !index::is_clip(&path) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_millis() as u64);
            clips.push((modified, path, metadata.len()));
        }
    }
    clips.sort_by_key(|clip| std::cmp::Reverse(clip.0));
    Ok(clips
        .into_iter()
        .take(limit)
        .filter_map(|(modified_ms, path, size_bytes)| {
            let info = probe_clip(&path)
                .inspect_err(
                    |error| tracing::warn!(%error, path = %path.display(), "clip can not be read"),
                )
                .ok()?;
            let thumbnail = paths::thumbnail_path(&path)
                .ok()
                .filter(|thumbnail| thumbnail.exists())
                .map(|thumbnail| thumbnail.to_string_lossy().into_owned());
            Some(ClipSummary {
                game: game_of(root, &path),
                path: path.to_string_lossy().into_owned(),
                modified_ms,
                size_bytes,
                duration_secs: info.duration_secs,
                tracks: info.tracks,
                thumbnail,
            })
        })
        .collect())
}

fn game_of(root: &Path, clip: &Path) -> String {
    clip.parent()
        .filter(|parent| *parent != root)
        .and_then(Path::file_name)
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

pub const STOP_FREE_BYTES: u64 = 300_000_000;
pub const WARN_FREE_BYTES: u64 = 2_000_000_000;

#[cfg(test)]
thread_local! {
    pub(crate) static FREE_BYTES: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn free_bytes(dir: &Path) -> Result<u64> {
    #[cfg(test)]
    if let Some(free) = FREE_BYTES.get() {
        return Ok(free);
    }
    Ok(disk_space(dir)?.free_bytes)
}

pub fn ensure_free_space(dir: &Path, needed: u64) -> Result<u64> {
    let free = free_bytes(dir)?;
    if free < needed.saturating_add(STOP_FREE_BYTES) {
        return Err(EngineError::DiskFull);
    }
    Ok(free)
}

// A video goes beside the one it comes from, which is not always on the drive of the clips.
fn ensure_room_for(dir: &Path, video_bytes: u64) -> Result<()> {
    let free = free_bytes(dir)?;
    let missing = video_bytes
        .saturating_add(STOP_FREE_BYTES)
        .saturating_sub(free);
    if missing == 0 {
        return Ok(());
    }
    tracing::warn!(dir = %dir.display(), free, video_bytes, "not enough room for the video");
    Err(EngineError::NotEnoughSpace {
        drive: drive_of(dir),
        missing_mb: missing.div_ceil(1_000_000),
    })
}

fn drive_of(dir: &Path) -> String {
    match dir.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                format!("{}:", char::from(letter))
            }
            _ => prefix.as_os_str().to_string_lossy().into_owned(),
        },
        _ => dir.display().to_string(),
    }
}

pub fn disk_space(path: &Path) -> Result<DiskSpace> {
    let existing = path
        .ancestors()
        .find(|ancestor| ancestor.exists())
        .unwrap_or(path);
    let mut free = 0u64;
    let mut total = 0u64;
    // SAFETY: the path string outlives the call and both out-pointers are valid.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(existing.as_os_str()),
            Some(&mut free),
            Some(&mut total),
            None,
        )
    }
    .map_err(|error| EngineError::Io(std::io::Error::other(error.message())))?;
    Ok(DiskSpace {
        free_bytes: free,
        total_bytes: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_is_the_folder_under_the_clips_root() {
        let root = Path::new(r"C:\Videos\PalaClips");
        assert_eq!(
            game_of(root, &root.join("Fortnite").join("clip.mp4")),
            "Fortnite"
        );
        assert_eq!(game_of(root, &root.join("clip.mp4")), "");
    }

    #[test]
    fn a_clips_folder_not_created_yet_is_empty_but_an_unreadable_one_is_an_error() {
        let root = std::env::temp_dir().join(format!("palaclips-recent-{}", std::process::id()));
        std::fs::remove_file(&root).ok();
        assert!(recent_clips(&root, 12).expect("missing").is_empty());
        std::fs::write(&root, b"").expect("write");
        assert!(recent_clips(&root, 12).is_err());
        std::fs::remove_file(&root).ok();
    }

    #[test]
    fn a_file_still_being_written_takes_no_place_among_the_recent_clips() {
        let root = scratch("recent", "partial");
        write_source(&root.join("done.mp4"), 1);
        std::fs::write(partial_path(&root.join("cut.mp4")), b"").expect("newer");
        let recent = recent_clips(&root, 1).expect("recent");
        let names: Vec<_> = recent
            .iter()
            .filter_map(|clip| Path::new(&clip.path).file_name())
            .collect();
        assert_eq!(names, ["done.mp4"]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn disk_space_of_a_missing_folder_uses_its_drive() {
        let space = disk_space(&std::env::temp_dir().join("palaclips-missing").join("deep"))
            .expect("disk space");
        assert!(space.total_bytes >= space.free_bytes);
        assert!(space.total_bytes > 0);
    }

    #[test]
    fn the_drive_without_room_is_named_the_way_windows_does() {
        for (dir, drive) in [
            ("D:\\Videos\\Clips", "D:"),
            ("\\\\?\\E:\\Clips", "E:"),
            ("\\\\nas\\clips\\2026", "\\\\nas\\clips"),
        ] {
            assert_eq!(drive_of(Path::new(dir)), drive);
        }
    }
}

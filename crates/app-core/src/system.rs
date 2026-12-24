use std::path::Path;

use palaclips_engine::events::Localized;
use palaclips_engine::library::{self, ClipSummary, disk_space};
use palaclips_engine::{games, paths};
use serde::Serialize;

use crate::AppCore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StorageStatus {
    pub clips_dir: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MemoryStatus {
    pub total_bytes: u64,
    pub available_bytes: u64,
}

pub fn memory_status() -> Result<MemoryStatus, Localized> {
    let (total_bytes, available_bytes) =
        paths::physical_memory().ok_or_else(|| Localized::new("memory_unreadable"))?;
    Ok(MemoryStatus {
        total_bytes,
        available_bytes,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PickedApp {
    pub exe_name: String,
    pub app_name: String,
}

impl PickedApp {
    pub fn at(path: &Path) -> Result<Self, Localized> {
        let exe_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| Localized::new("not_an_application"))?;
        Ok(Self {
            app_name: games::app_name(path, &exe_name),
            exe_name,
        })
    }
}

impl AppCore {
    pub fn storage_status(&self) -> Result<StorageStatus, Localized> {
        let root = self.clips_root()?;
        let space = disk_space(&root)?;
        Ok(StorageStatus {
            clips_dir: root.to_string_lossy().into_owned(),
            free_bytes: space.free_bytes,
            total_bytes: space.total_bytes,
        })
    }

    pub fn recent_clips(&self, limit: usize) -> Result<Vec<ClipSummary>, Localized> {
        let root = self.clips_root()?;
        self.check_folder(&root)?;
        Ok(library::recent_clips(&root, limit)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestApp;

    #[test]
    fn the_storage_status_describes_the_disk_of_the_clips_folder() {
        let app = TestApp::new("storage-status");
        let status = app.core.storage_status().expect("status");
        assert_eq!(status.clips_dir, app.clips_dir().to_string_lossy());
        assert!(status.total_bytes > 0);
        assert!(status.free_bytes <= status.total_bytes);
    }

    #[test]
    fn the_recent_clips_come_from_the_chosen_folder_up_to_the_limit() {
        let app = TestApp::new("recent-clips");
        assert!(app.core.recent_clips(12).expect("none").is_empty());
        app.clip("first");
        app.clip("second");
        assert_eq!(app.core.recent_clips(12).expect("both").len(), 2);
        assert_eq!(app.core.recent_clips(1).expect("one").len(), 1);
    }

    #[test]
    fn a_lost_clips_folder_is_neither_read_as_empty_nor_created_again() {
        let app = TestApp::new("recent-clips-lost");
        app.clip("lost");
        app.core.open_library().expect("library");
        app.lose_clips_dir();
        let recent = app.core.recent_clips(12).expect_err("lost");
        assert_eq!(recent.code, "clips_folder_unreachable");
        let opened = app.core.open_clips_dir().expect_err("lost");
        assert_eq!(opened.code, "clips_folder_unreachable");
        assert!(!app.clips_dir().exists());
    }

    #[test]
    fn a_picked_application_is_known_by_its_file_name() {
        let picked = PickedApp::at(Path::new(r"C:\Games\missing-game.exe")).expect("picked");
        assert_eq!(picked.exe_name, "missing-game.exe");
        assert!(!picked.app_name.is_empty());
        let refused = PickedApp::at(Path::new(r"C:\")).expect_err("refused");
        assert_eq!(refused.code, "not_an_application");
    }

    #[test]
    fn the_available_memory_never_exceeds_the_total() {
        let memory = memory_status().expect("memory");
        assert!(memory.total_bytes > 0);
        assert!(memory.available_bytes <= memory.total_bytes);
    }
}

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayStorage {
    Ram,
    Disk,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplaySettings {
    pub arm_on_startup: bool,
    pub duration_secs: u32,
    pub after_secs: u32,
    pub storage: ReplayStorage,
    pub disk_dir: Option<PathBuf>,
}

pub const MAX_AFTER_SECS: u32 = 600;
// The chosen folder may hold files of the user: the segments stay apart from them.
pub(crate) const DISK_FOLDER: &str = "PalaClips replay";

pub fn buffer_folder_in(chosen: &Path) -> PathBuf {
    chosen.join(DISK_FOLDER)
}

impl Default for ReplaySettings {
    fn default() -> Self {
        Self {
            arm_on_startup: true,
            duration_secs: 60,
            after_secs: 0,
            storage: ReplayStorage::Ram,
            disk_dir: None,
        }
    }
}

impl ReplaySettings {
    pub(super) fn validate(&self) -> Result<()> {
        if !(5..=3_600).contains(&self.duration_secs) {
            return Err(EngineError::InvalidConfig(
                "the replay duration must be between 5 s and 60 min".into(),
            ));
        }
        if self.after_secs > MAX_AFTER_SECS {
            return Err(EngineError::InvalidConfig(
                "the duration after the press must be between 0 s and 10 min".into(),
            ));
        }
        if let Some(dir) = &self.disk_dir
            && !dir.is_absolute()
        {
            return Err(EngineError::InvalidConfig(
                "the folder of the replay buffer must be a full path (e.g. D:\\Buffer)".into(),
            ));
        }
        Ok(())
    }

    pub fn disk_folder(&self) -> Result<PathBuf> {
        self.disk_dir
            .as_ref()
            .map_or_else(crate::paths::replay_spool_dir, |dir| {
                Ok(buffer_folder_in(dir))
            })
    }

    // Where the segments go: nowhere when the replay stays in memory.
    pub(crate) fn same_place(&self, other: &Self) -> bool {
        self.storage == other.storage
            && (self.storage == ReplayStorage::Ram || self.disk_dir == other.disk_dir)
    }
}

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
}

pub const MAX_AFTER_SECS: u32 = 600;

impl Default for ReplaySettings {
    fn default() -> Self {
        Self {
            arm_on_startup: true,
            duration_secs: 60,
            after_secs: 0,
            storage: ReplayStorage::Ram,
        }
    }
}

impl ReplaySettings {
    pub(super) fn validate(&self) -> Result<()> {
        if !(5..=3_600).contains(&self.duration_secs) {
            return Err(EngineError::InvalidConfig(
                "la durée du replay doit être entre 5 s et 60 min".into(),
            ));
        }
        if self.after_secs > MAX_AFTER_SECS {
            return Err(EngineError::InvalidConfig(
                "la durée après l'appui doit être entre 0 s et 10 min".into(),
            ));
        }
        Ok(())
    }
}

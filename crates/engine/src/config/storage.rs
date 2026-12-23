use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSettings {
    pub clips_dir: Option<std::path::PathBuf>,
    pub game_names: std::collections::BTreeMap<String, String>,
    pub quota_gb: Option<u32>,
}

impl StorageSettings {
    pub(super) fn validate(&self) -> Result<()> {
        if let Some(dir) = &self.clips_dir
            && !dir.is_absolute()
        {
            return Err(EngineError::InvalidConfig(
                "le dossier des clips doit être un chemin complet (ex. D:\\Clips)".into(),
            ));
        }
        for name in self.game_names.values() {
            check_file_name(name)?;
        }
        if let Some(quota) = self.quota_gb
            && !QUOTA_GB.contains(&quota)
        {
            return Err(EngineError::InvalidConfig(
                "le quota doit être entre 1 et 100 000 Go".into(),
            ));
        }
        Ok(())
    }

    pub fn quota_bytes(&self) -> Option<u64> {
        self.quota_gb.map(quota_bytes)
    }

    pub fn clips_root(&self) -> Result<std::path::PathBuf> {
        self.clips_dir
            .clone()
            .map_or_else(crate::paths::default_clips_dir, Ok)
    }
}

pub fn quota_bytes(quota_gb: u32) -> u64 {
    u64::from(quota_gb) * 1_000_000_000
}

pub const QUOTA_GB: std::ops::RangeInclusive<u32> = 1..=100_000;

pub fn check_file_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(EngineError::InvalidName(
            NameProblem::Empty,
            name.to_owned(),
        ));
    }
    if crate::games::sanitize(name) != name {
        return Err(EngineError::InvalidName(
            NameProblem::ForbiddenCharacters,
            name.to_owned(),
        ));
    }
    if is_reserved_folder_name(name) {
        return Err(EngineError::InvalidName(
            NameProblem::Reserved,
            name.to_owned(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProblem {
    Empty,
    ForbiddenCharacters,
    Reserved,
}

fn is_reserved_folder_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes().get(3..), Some([b'1'..=b'9'])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_go_to_the_chosen_folder_or_to_the_default_one() {
        let mut storage = StorageSettings::default();
        assert_eq!(
            storage.clips_root().expect("default"),
            crate::paths::default_clips_dir().expect("videos")
        );
        storage.clips_dir = Some("D:\\Clips".into());
        assert_eq!(
            storage.clips_root().expect("chosen"),
            std::path::Path::new("D:\\Clips")
        );
    }
}

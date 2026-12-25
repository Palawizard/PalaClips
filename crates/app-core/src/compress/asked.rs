use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use palaclips_engine::events::Localized;
use palaclips_engine::library::{CompressRequest, CompressResult, compressed_name};
use palaclips_engine::{EngineError, paths};
use serde::Serialize;

use super::CompressInput;
use crate::AppCore;

// Who asked for a compression, known before the queue gives it a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Asked {
    pub ticket: u32,
    // Its file goes to the clipboard, and never among the clips.
    pub copies: bool,
}

// The clipboard only holds the path of a file: it has to stay as long as someone may paste it.
pub fn forget_copies() {
    match paths::copies_dir() {
        Ok(dir) => forget(&dir),
        Err(error) => tracing::warn!(%error, "dossier des copies introuvable"),
    }
}

fn forget(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            tracing::warn!(%error, dir = %dir.display(), "anciennes copies gardées");
        }
        _ => {}
    }
}

impl AppCore {
    // Named as it starts: a name chosen earlier may have been taken by another file of the queue.
    pub(super) fn request_of(&self, input: CompressInput) -> Result<CompressRequest, Localized> {
        let CompressInput {
            source: asked,
            plan,
            asked: by,
        } = input;
        let source = PathBuf::from(asked.path);
        let beside = if by.is_some_and(|by| by.copies) {
            let dir = self.paths.copies()?;
            std::fs::create_dir_all(&dir).map_err(EngineError::from)?;
            dir.join(source.file_name().unwrap_or_default())
        } else {
            source.clone()
        };
        Ok(CompressRequest {
            output: compressed_name(&beside, asked.target_bytes),
            source,
            target_bytes: asked.target_bytes,
            codec: asked.codec,
            all_tracks: asked.all_tracks,
            audio: asked.audio,
            start_secs: asked.start_secs,
            end_secs: asked.end_secs,
            plan,
        })
    }

    pub(super) fn hand_over(&self, written: CompressResult) -> Result<CompressResult, Localized> {
        let path = PathBuf::from(&written.path);
        if let Err(error) = self.shell.copy_files(std::slice::from_ref(&path)) {
            tracing::warn!(%error, "vidéo compressée non copiée");
            if let Err(error) = std::fs::remove_file(&path) {
                tracing::warn!(%error, path = %path.display(), "copie gardée");
            }
            return Err(error.into());
        }
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    #[test]
    fn copies_of_the_last_time_are_forgotten() {
        let scratch = Scratch::new("copies");
        let dir = scratch.join("copies");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("ace_20MB.mp4"), b"video").expect("copy");
        std::fs::write(scratch.join("clip.mp4"), b"video").expect("clip");
        forget(&dir);
        forget(&dir);
        assert!(!dir.exists() && scratch.join("clip.mp4").exists());
    }
}

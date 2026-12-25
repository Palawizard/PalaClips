use std::fs::{File, rename};
use std::time::SystemTime;

use super::*;

impl Library {
    // The extract takes the name, the date and the place of the clip, whose file goes to the recycle bin.
    // It goes there under another name: put back from the bin, it does not fall on the extract.
    pub fn replace(
        &self,
        clip: &Path,
        extract: &Path,
        aside: &Path,
        keeps_mix: bool,
        recycle: impl Fn(&Path) -> Result<()>,
    ) -> Result<()> {
        let written = modified(extract)?;
        date(extract, modified(clip)?)?;
        if let Err(error) = swap(clip, extract, aside, recycle) {
            if let Err(error) = date(extract, written) {
                tracing::warn!(%error, extract = %extract.display(), "date de l'extrait non rendue");
            }
            return Err(error);
        }
        if let Err(error) = self.replaced(clip, extract, keeps_mix) {
            tracing::warn!(%error, clip = %clip.display(), "clip remplacé mal relu");
        }
        Ok(())
    }

    // A quota was agreed to with this clip: a new size does not make it a clip nobody counted.
    fn replaced(&self, clip: &Path, extract: &Path, keeps_mix: bool) -> Result<()> {
        self.forget_deleted(extract)?;
        std::fs::remove_file(paths::thumbnail_in(&self.thumbnails, clip)).ok();
        let counted_ms: Option<i64> = self
            .conn
            .query_row(
                "SELECT counted_ms FROM clips WHERE path = ?1",
                params![key(clip)],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?
            .flatten();
        let metadata = std::fs::metadata(clip)?;
        self.index(&Scanned {
            path: clip.to_path_buf(),
            modified_ms: modified_ms(&metadata),
            size_bytes: metadata.len(),
        })?;
        self.conn
            .execute(
                "UPDATE clips SET counted_ms = ?2, mix = CASE WHEN ?3 THEN mix END WHERE path = ?1",
                params![key(clip), counted_ms, keeps_mix],
            )
            .map_err(db_error)?;
        Ok(())
    }
}

fn modified(path: &Path) -> Result<SystemTime> {
    let metadata = std::fs::metadata(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => EngineError::FileMissing,
        _ => error.into(),
    })?;
    Ok(metadata.modified()?)
}

fn date(path: &Path, modified: SystemTime) -> Result<()> {
    let file = File::options().write(true).open(path);
    file.and_then(|file| file.set_modified(modified))
        .map_err(|error| refused(path, error))
}

fn refused(path: &Path, error: std::io::Error) -> EngineError {
    if is_used_by_another(&error) {
        let name = path.file_name().unwrap_or_default();
        return EngineError::ClipBusy(name.to_string_lossy().into_owned());
    }
    error.into()
}

// The clip is only set aside until the extract is in its place: whatever stops this, both files are there.
fn swap(
    clip: &Path,
    extract: &Path,
    aside: &Path,
    recycle: impl Fn(&Path) -> Result<()>,
) -> Result<()> {
    rename(clip, aside).map_err(|error| refused(clip, error))?;
    if let Err(error) = rename(extract, clip) {
        put_back(aside, clip);
        return Err(refused(extract, error));
    }
    match recycle(aside) {
        Err(error) if aside.exists() => {
            put_back(clip, extract);
            put_back(aside, clip);
            Err(error)
        }
        Err(error) => {
            tracing::warn!(%error, clip = %clip.display(), "original parti malgré une erreur de la Corbeille");
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

fn put_back(from: &Path, to: &Path) {
    if let Err(error) = rename(from, to) {
        tracing::error!(%error, from = %from.display(), to = %to.display(), "fichier non remis en place");
    }
}

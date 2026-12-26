use std::fs::{File, rename};
use std::time::{Duration, SystemTime};

use super::*;

const TRIES: usize = 40;
const NEXT_TRY: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub struct NotReplaced {
    pub error: EngineError,
    // The extract has the name of the clip all the same: only the original was not put away as it should.
    pub in_place: bool,
}

impl From<EngineError> for NotReplaced {
    fn from(error: EngineError) -> Self {
        Self {
            error,
            in_place: false,
        }
    }
}

impl Library {
    // The original goes to the recycle bin under another name: put back from there, it does not fall on the extract.
    pub fn replace(
        &self,
        clip: &Path,
        extract: &Path,
        aside: &Path,
        keeps_mix: bool,
        recycle: impl Fn(&Path) -> Result<()>,
    ) -> std::result::Result<(), NotReplaced> {
        let written = modified(extract)?;
        let dated = modified(clip)?;
        self.know_aside(clip, aside)?;
        let swapped = date(extract, dated).and_then(|()| swap(clip, extract, aside, recycle));
        let in_place = match &swapped {
            Ok(()) | Err(EngineError::OriginalMaybeLost) => true,
            Err(EngineError::OriginalAside(_)) => !extract.exists() && clip.exists(),
            Err(_) => false,
        };
        if !in_place {
            if let Err(error) = date(extract, written) {
                tracing::warn!(%error, extract = %extract.display(), "date of the extract not given back");
            }
        } else if let Err(error) = self.replaced(clip, extract, keeps_mix) {
            tracing::warn!(%error, clip = %clip.display(), "replaced clip not read again");
        }
        if !matches!(swapped, Err(EngineError::OriginalAside(_)))
            && let Err(error) = self.forget_deleted(aside)
        {
            tracing::warn!(%error, aside = %aside.display(), "temporary name still in the index");
        }
        swapped.map_err(|error| NotReplaced { error, in_place })
    }

    // Written before anything moves: an original left there, even by a power cut, is still a favorite and still counted.
    pub(super) fn know_aside(&self, clip: &Path, aside: &Path) -> Result<()> {
        let name = aside.file_stem().unwrap_or_default().to_string_lossy();
        self.conn
            .execute(
                "INSERT OR REPLACE INTO clips
                     (path, name, game, kind, modified_ms, size_bytes, duration_secs, fps, tracks, favorite, mix, counted_ms)
                 SELECT ?2, ?3, game, kind, 0, size_bytes, duration_secs, fps, tracks, favorite, mix, counted_ms
                 FROM clips WHERE path = ?1",
                params![key(clip), key(aside), name],
            )
            .map_err(db_error)?;
        Ok(())
    }

    // A quota was agreed to with this clip: a new size does not make it a clip nobody counted.
    fn replaced(&self, clip: &Path, extract: &Path, keeps_mix: bool) -> Result<()> {
        self.forget_deleted(extract)?;
        match std::fs::remove_file(paths::thumbnail_in(&self.thumbnails, clip)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                tracing::warn!(%error, clip = %clip.display(), "image of the original kept");
            }
            _ => {}
        }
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

pub fn delete_for_good(clip: &Path) -> Result<()> {
    std::fs::remove_file(clip).map_err(|error| refused(clip, error))
}

pub(super) fn refused(path: &Path, error: std::io::Error) -> EngineError {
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
        let error = refused(extract, error);
        tracing::warn!(%error, extract = %extract.display(), "extract not put in the place of the clip");
        return Err(put_back(&[(aside, clip)], aside).err().unwrap_or(error));
    }
    let recycled = recycle(aside);
    // A disk that was unplugged does not prove that the original is in the recycle bin.
    let gone = clip.exists() && matches!(aside.try_exists(), Ok(false));
    match recycled {
        Ok(()) if gone => Ok(()),
        Err(error) if gone => {
            tracing::warn!(%error, clip = %clip.display(), "the original is gone despite an error of the recycle bin");
            Err(EngineError::OriginalMaybeLost)
        }
        recycled => {
            let error = recycled.err().unwrap_or(EngineError::NoRecycleBin);
            tracing::warn!(%error, clip = %clip.display(), "original not sent to the recycle bin");
            put_back(&[(clip, extract), (aside, clip)], aside)?;
            Err(error)
        }
    }
}

// A rename overwrites what it finds: a step that fails stops the next ones, which would fall on its file.
fn put_back(steps: &[(&Path, &Path)], aside: &Path) -> Result<()> {
    for (from, to) in steps {
        if let Err(error) = rename_with_patience(from, to) {
            tracing::error!(%error, from = %from.display(), to = %to.display(), "file not put back in its place");
            let name = aside.file_name().unwrap_or_default();
            return Err(EngineError::OriginalAside(
                name.to_string_lossy().into_owned(),
            ));
        }
    }
    Ok(())
}

// An antivirus or the indexer of Windows reads a file that has just moved.
fn rename_with_patience(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 1..TRIES {
        if rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(NEXT_TRY);
    }
    rename(from, to)
}

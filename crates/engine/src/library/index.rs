use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_SYSTEM;

use super::{probe_clip, thumbnail_from_file};
use crate::config::check_file_name;
use crate::error::{EngineError, Result};
use crate::paths;
use crate::record::Journal;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS clips (
    path TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    game TEXT NOT NULL,
    kind TEXT NOT NULL,
    modified_ms INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    duration_secs REAL NOT NULL,
    fps REAL NOT NULL DEFAULT -1,
    tracks TEXT NOT NULL,
    thumbnail TEXT,
    favorite INTEGER NOT NULL DEFAULT 0,
    mix TEXT
);
CREATE INDEX IF NOT EXISTS clips_by_date ON clips(modified_ms);
CREATE TABLE IF NOT EXISTS missing_clips (
    path TEXT PRIMARY KEY,
    favorite INTEGER NOT NULL,
    mix TEXT
);
";

const CLIP_COLUMNS: &str = "path, name, game, kind, modified_ms, size_bytes, duration_secs, tracks, thumbnail, favorite, fps";

fn clip_row(row: &rusqlite::Row) -> rusqlite::Result<Clip> {
    let kind: String = row.get(3)?;
    let tracks: String = row.get(7)?;
    Ok(Clip {
        path: row.get(0)?,
        name: row.get(1)?,
        game: row.get(2)?,
        kind: if kind == "replay" {
            ClipKind::Replay
        } else {
            ClipKind::Recording
        },
        modified_ms: row.get::<_, i64>(4)? as u64,
        size_bytes: row.get::<_, i64>(5)? as u64,
        duration_secs: row.get(6)?,
        tracks: serde_json::from_str(&tracks).unwrap_or_default(),
        thumbnail: row.get(8)?,
        favorite: row.get(9)?,
        fps: row.get(10)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    Replay,
    Recording,
}

impl ClipKind {
    fn of(name: &str) -> Self {
        let mut parts = name.rsplit('_');
        let last = parts.next().unwrap_or_default();
        let replay = last == "replay"
            || (last.chars().all(|c| c.is_ascii_digit()) && parts.next() == Some("replay"));
        if replay {
            Self::Replay
        } else {
            Self::Recording
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Replay => "replay",
            Self::Recording => "recording",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Clip {
    pub path: String,
    pub name: String,
    pub game: String,
    pub kind: ClipKind,
    pub modified_ms: u64,
    pub size_bytes: u64,
    pub duration_secs: f64,
    pub fps: f64,
    pub tracks: Vec<String>,
    pub thumbnail: Option<String>,
    pub favorite: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipSort {
    #[default]
    Newest,
    Oldest,
    Largest,
    Longest,
    Name,
}

impl ClipSort {
    fn order_by(self) -> &'static str {
        match self {
            Self::Newest => "modified_ms DESC",
            Self::Oldest => "modified_ms ASC",
            Self::Largest => "size_bytes DESC",
            Self::Longest => "duration_secs DESC",
            Self::Name => "name COLLATE NOCASE ASC",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ClipQuery {
    pub game: Option<String>,
    pub kind: Option<ClipKind>,
    pub favorites: bool,
    pub since_ms: Option<u64>,
    pub search: Option<String>,
    pub sort: ClipSort,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    pub indexed: usize,
    pub removed: usize,
}

#[derive(Debug, Default)]
pub struct QuotaOutcome {
    pub deleted: Vec<Clip>,
    pub refused: Vec<Clip>,
}

pub struct Library {
    conn: Connection,
    root: PathBuf,
    thumbnails: PathBuf,
    journal: Option<Journal>,
    // Its clips are not all in the index.
    unread: Option<Unread>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

fn db_error(error: rusqlite::Error) -> EngineError {
    EngineError::Library(error.to_string())
}

struct Scanned {
    path: PathBuf,
    modified_ms: u64,
    size_bytes: u64,
}

fn is_clip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
        && !path
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy().ends_with(".part"))
}

struct Unread {
    path: PathBuf,
    // Access denied: only a change of the rights can end it, and it comes with an event.
    refused: bool,
}

impl Unread {
    fn yet(path: PathBuf) -> Self {
        Self {
            path,
            refused: false,
        }
    }
}

#[derive(Default)]
struct Scan {
    files: Vec<Scanned>,
    unreadable: Vec<Unread>,
}

impl Scan {
    fn of(root: &Path) -> std::io::Result<Self> {
        let mut scan = Self::default();
        for dir in scan.read(root)? {
            if let Err(error) = scan.read(&dir)
                && error.kind() != ErrorKind::NotFound
            {
                scan.skip(dir, &error);
            }
        }
        Ok(scan)
    }

    fn read(&mut self, dir: &Path) -> std::io::Result<Vec<PathBuf>> {
        let mut folders = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                folders.push(path);
            } else if is_clip(&path) {
                match entry.metadata() {
                    Ok(metadata) => self.files.push(Scanned {
                        modified_ms: modified_ms(&metadata),
                        size_bytes: metadata.len(),
                        path,
                    }),
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => self.skip(path, &error),
                }
            }
        }
        Ok(folders)
    }

    fn skip(&mut self, path: PathBuf, error: &std::io::Error) {
        tracing::warn!(%error, path = %path.display(), "illisible, index des clips gardé tel quel");
        self.unreadable.push(Unread {
            path,
            refused: error.kind() == ErrorKind::PermissionDenied,
        });
    }

    fn proves_gone(&self, path: &Path) -> bool {
        !self
            .unreadable
            .iter()
            .any(|unreadable| path.starts_with(&unreadable.path))
    }

    fn may_hide_clips(self) -> Option<Unread> {
        let unreadable = self.unreadable.into_iter();
        unreadable
            .filter(|unread| !belongs_to_windows(&unread.path))
            .min_by_key(|unread| unread.refused)
    }
}

// "System Volume Information", at the root of every drive, is never readable.
fn belongs_to_windows(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.file_attributes() & FILE_ATTRIBUTE_SYSTEM.0 != 0)
}

// An invalid video that can be read hides nothing: only a file that Windows does not give may be a clip.
fn refused_by_windows(path: &Path) -> Option<std::io::Error> {
    let read = std::fs::File::open(path).and_then(|mut file| file.read(&mut [0]));
    read.err()
        .filter(|error| error.kind() != ErrorKind::NotFound)
}

fn modified_ms(metadata: &std::fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64)
}

fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Library {
    pub fn open(
        db: &Path,
        root: PathBuf,
        thumbnails: PathBuf,
        journal: Option<Journal>,
    ) -> Result<Self> {
        if let Some(dir) = db.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(db).map_err(db_error)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(db_error)?;
        conn.execute_batch(SCHEMA).map_err(db_error)?;
        for (column, definition) in [("fps", "REAL NOT NULL DEFAULT -1"), ("mix", "TEXT")] {
            let exists = conn
                .prepare("SELECT 1 FROM pragma_table_info('clips') WHERE name = ?1")
                .and_then(|mut statement| statement.exists([column]))
                .map_err(db_error)?;
            if !exists {
                conn.execute_batch(&format!(
                    "ALTER TABLE clips ADD COLUMN {column} {definition}"
                ))
                .map_err(db_error)?;
            }
        }
        Ok(Self {
            conn,
            unread: Some(Unread::yet(root.clone())),
            root,
            thumbnails,
            journal,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn set_root(&mut self, root: PathBuf) {
        self.unread = Some(Unread::yet(root.clone()));
        self.root = root;
    }

    // The part of the folder that could not be read, once the folder itself was.
    pub fn left_unread(&self) -> Result<Option<String>> {
        let unread = self.unread.as_ref().map(|unread| &unread.path);
        if unread == Some(&self.root) || !self.root.is_dir() {
            let root = self.root.display().to_string();
            return Err(EngineError::FolderNotRead(root));
        }
        Ok(unread.map(|path| path.display().to_string()))
    }

    pub fn check_read(&self) -> Result<()> {
        match self.left_unread()? {
            Some(unread) => Err(EngineError::FolderNotRead(unread)),
            None => Ok(()),
        }
    }

    fn in_progress(&self) -> Result<HashSet<PathBuf>> {
        let Some(journal) = &self.journal else {
            return Ok(HashSet::new());
        };
        let entries = journal.entries()?;
        Ok(entries.into_iter().map(|(_, path)| path).collect())
    }

    fn in_progress_if_known(&self) -> HashSet<PathBuf> {
        self.in_progress().unwrap_or_else(|error| {
            tracing::warn!(%error, "enregistrements en cours inconnus");
            HashSet::new()
        })
    }

    fn under_root(&self, path: &Path) -> bool {
        match path.parent() {
            Some(parent) if parent == self.root => true,
            Some(parent) => parent.parent() == Some(self.root.as_path()),
            None => false,
        }
    }

    fn known(&self) -> Result<HashMap<String, (u64, u64)>> {
        let mut statement = self
            .conn
            .prepare("SELECT path, modified_ms, size_bytes, fps FROM clips")
            .map_err(db_error)?;
        let rows = statement
            .query_map([], |row| {
                let probed = row.get::<_, f64>(3)? >= 0.0;
                Ok((
                    row.get::<_, String>(0)?,
                    if probed {
                        (row.get::<_, i64>(1)? as u64, row.get::<_, i64>(2)? as u64)
                    } else {
                        (0, 0)
                    },
                ))
            })
            .map_err(db_error)?;
        let mut known = HashMap::new();
        for row in rows {
            let (path, stamp) = row.map_err(db_error)?;
            if self.under_root(Path::new(&path)) {
                known.insert(path, stamp);
            }
        }
        Ok(known)
    }

    pub fn sync(&mut self) -> Result<SyncReport> {
        self.unread = Some(Unread::yet(self.root.clone()));
        let mut known = self.known()?;
        if known.is_empty() {
            std::fs::create_dir_all(&self.root)?;
        } else {
            self.check_root()?;
        }
        let in_progress = self.in_progress_if_known();
        let mut report = SyncReport::default();
        let mut scan = Scan::of(&self.root)
            .map_err(|error| EngineError::Library(format!("{} : {error}", self.root.display())))?;
        for file in &std::mem::take(&mut scan.files) {
            let stamp = known.remove(&key(&file.path));
            if in_progress.contains(&file.path)
                || stamp == Some((file.modified_ms, file.size_bytes))
            {
                continue;
            }
            if self.index(file)? {
                report.indexed += 1;
            } else if let Some(error) = refused_by_windows(&file.path) {
                scan.skip(file.path.clone(), &error);
            }
        }
        report.removed = self.forget_missing(known.keys().map(Path::new), &scan)?;
        self.unread = scan.may_hide_clips();
        Ok(report)
    }

    fn check_root(&self) -> Result<()> {
        if self.root.is_dir() {
            return Ok(());
        }
        Err(EngineError::Library(format!(
            "{} : dossier introuvable",
            self.root.display()
        )))
    }

    fn forget_missing<'a>(
        &self,
        missing: impl Iterator<Item = &'a Path>,
        scan: &Scan,
    ) -> Result<usize> {
        self.check_root()?;
        let mut removed = 0;
        for path in missing.filter(|path| scan.proves_gone(path)) {
            self.set_aside(path)?;
            removed += 1;
        }
        Ok(removed)
    }

    pub fn apply_changes(&mut self, paths: &[PathBuf]) -> Result<SyncReport> {
        let unread = self.unread.as_ref();
        let read_again = unread.is_some_and(|unread| !unread.refused) && self.root.is_dir();
        if read_again || paths.iter().any(|path| !is_clip(path)) {
            return self.sync();
        }
        let in_progress = self.in_progress_if_known();
        let mut report = SyncReport::default();
        for path in paths {
            if in_progress.contains(path) || !self.under_root(path) {
                continue;
            }
            match std::fs::metadata(path) {
                Ok(metadata) if metadata.is_file() => {
                    let file = Scanned {
                        modified_ms: modified_ms(&metadata),
                        size_bytes: metadata.len(),
                        path: path.clone(),
                    };
                    if self.index(&file)? {
                        report.indexed += 1;
                    } else if let Some(error) = refused_by_windows(path) {
                        tracing::warn!(%error, path = %path.display(), "clip à relire");
                        self.unread = Some(Unread::yet(path.clone()));
                    }
                }
                Err(error) if error.kind() != ErrorKind::NotFound || !self.root.is_dir() => {
                    tracing::warn!(%error, path = %path.display(), "clip injoignable, gardé dans l'index");
                }
                _ => {
                    if self.set_aside(path)? {
                        report.removed += 1;
                    }
                }
            }
        }
        Ok(report)
    }

    fn index(&self, file: &Scanned) -> Result<bool> {
        let info = match probe_clip(&file.path) {
            Ok(info) => info,
            Err(error) => {
                tracing::warn!(%error, path = %file.path.display(), "clip illisible, non indexé");
                return Ok(false);
            }
        };
        let name = file
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let game = file
            .path
            .parent()
            .filter(|parent| *parent != self.root)
            .and_then(Path::file_name)
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let thumbnail = paths::thumbnail_in(&self.thumbnails, &file.path);
        let shown = thumbnail.exists()
            || thumbnail_from_file(&file.path, &thumbnail)
                .inspect_err(|error| {
                    tracing::debug!(%error, path = %file.path.display(), "miniature non créée");
                })
                .is_ok();
        let thumbnail = shown.then(|| key(&thumbnail));
        let tracks = serde_json::to_string(&info.tracks)
            .map_err(|error| EngineError::Library(error.to_string()))?;
        let change = self.conn.unchecked_transaction().map_err(db_error)?;
        self.conn
            .execute(
                "INSERT INTO clips (path, name, game, kind, modified_ms, size_bytes, duration_secs, tracks, thumbnail, fps)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(path) DO UPDATE SET name = ?2, game = ?3, kind = ?4, modified_ms = ?5,
                     size_bytes = ?6, duration_secs = ?7, tracks = ?8, thumbnail = ?9, fps = ?10",
                params![
                    key(&file.path),
                    name,
                    game,
                    ClipKind::of(&name).as_str(),
                    file.modified_ms as i64,
                    file.size_bytes as i64,
                    info.duration_secs,
                    tracks,
                    thumbnail,
                    info.fps,
                ],
            )
            .map_err(db_error)?;
        self.restore(&file.path)?;
        change.commit().map_err(db_error)?;
        Ok(true)
    }

    fn restore(&self, path: &Path) -> Result<()> {
        self.conn
            .execute(
                "UPDATE clips SET favorite = missing_clips.favorite, mix = missing_clips.mix
                 FROM missing_clips WHERE clips.path = ?1 AND missing_clips.path = ?1",
                params![key(path)],
            )
            .map_err(db_error)?;
        self.drop_set_aside(path)
    }

    fn set_aside(&self, path: &Path) -> Result<bool> {
        let change = self.conn.unchecked_transaction().map_err(db_error)?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO missing_clips (path, favorite, mix)
                 SELECT path, favorite, mix FROM clips
                 WHERE path = ?1 AND (favorite OR mix IS NOT NULL)",
                params![key(path)],
            )
            .map_err(db_error)?;
        let forgotten = self.forget(path)?;
        change.commit().map_err(db_error)?;
        Ok(forgotten)
    }

    fn drop_set_aside(&self, path: &Path) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM missing_clips WHERE path = ?1",
                params![key(path)],
            )
            .map_err(db_error)?;
        Ok(())
    }

    fn forget(&self, path: &Path) -> Result<bool> {
        let removed = self
            .conn
            .execute("DELETE FROM clips WHERE path = ?1", params![key(path)])
            .map_err(db_error)?;
        Ok(removed > 0)
    }

    pub fn clip(&self, path: &Path) -> Result<Option<Clip>> {
        self.conn
            .query_row(
                &format!("SELECT {CLIP_COLUMNS} FROM clips WHERE path = ?1"),
                params![key(path)],
                clip_row,
            )
            .optional()
            .map_err(db_error)
    }

    pub fn query(&self, query: &ClipQuery) -> Result<Vec<Clip>> {
        let sql = format!(
            "SELECT {CLIP_COLUMNS}
             FROM clips
             WHERE (?1 IS NULL OR game = ?1)
               AND (?2 IS NULL OR kind = ?2)
               AND (?3 = 0 OR favorite = 1)
               AND (?4 IS NULL OR modified_ms >= ?4)
               AND (?5 IS NULL OR instr(lower(name), lower(?5)) > 0 OR instr(lower(game), lower(?5)) > 0)
             ORDER BY {}
             LIMIT ?6",
            query.sort.order_by()
        );
        let mut statement = self.conn.prepare(&sql).map_err(db_error)?;
        let search = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|search| !search.is_empty());
        let rows = statement
            .query_map(
                params![
                    query.game,
                    query.kind.map(ClipKind::as_str),
                    query.favorites,
                    query.since_ms.map(|since| since as i64),
                    search,
                    query.limit.map_or(-1, i64::from),
                ],
                clip_row,
            )
            .map_err(db_error)?;
        let mut clips = Vec::new();
        for row in rows {
            let clip = row.map_err(db_error)?;
            if self.under_root(Path::new(&clip.path)) {
                clips.push(clip);
            }
        }
        Ok(clips)
    }

    pub fn games(&self) -> Result<Vec<String>> {
        let mut statement = self
            .conn
            .prepare("SELECT DISTINCT game, path FROM clips ORDER BY game COLLATE NOCASE")
            .map_err(db_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db_error)?;
        let mut games = Vec::new();
        for row in rows {
            let (game, path) = row.map_err(db_error)?;
            if self.under_root(Path::new(&path)) && games.last() != Some(&game) {
                games.push(game);
            }
        }
        Ok(games)
    }

    pub fn set_favorite(&self, path: &Path, favorite: bool) -> Result<()> {
        self.conn
            .execute(
                "UPDATE clips SET favorite = ?2 WHERE path = ?1",
                params![key(path), favorite],
            )
            .map_err(db_error)?;
        Ok(())
    }

    pub fn set_mix(&self, path: &Path, mix: &str) -> Result<()> {
        self.conn
            .execute(
                "UPDATE clips SET mix = ?2 WHERE path = ?1",
                params![key(path), mix],
            )
            .map_err(db_error)?;
        Ok(())
    }

    pub fn mix(&self, path: &Path) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT mix FROM clips WHERE path = ?1",
                params![key(path)],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?
            .flatten())
    }

    pub fn rename(&self, path: &Path, name: &str) -> Result<PathBuf> {
        let name = name.trim();
        check_file_name(name)?;
        let renamed = path.with_file_name(format!("{name}.mp4"));
        if renamed == path {
            return Ok(renamed);
        }
        if renamed.exists() {
            return Err(EngineError::ClipNameTaken(name.to_owned()));
        }
        std::fs::rename(path, &renamed)?;
        let old = paths::thumbnail_in(&self.thumbnails, path);
        let new = paths::thumbnail_in(&self.thumbnails, &renamed);
        let thumbnail = std::fs::rename(&old, &new).ok().map(|()| key(&new));
        let change = self.conn.unchecked_transaction().map_err(db_error)?;
        self.conn
            .execute(
                "UPDATE clips SET path = ?2, name = ?3, kind = ?4, thumbnail = ?5 WHERE path = ?1",
                params![
                    key(path),
                    key(&renamed),
                    name,
                    ClipKind::of(name).as_str(),
                    thumbnail
                ],
            )
            .map_err(db_error)?;
        self.drop_set_aside(&renamed)?;
        change.commit().map_err(db_error)?;
        Ok(renamed)
    }

    pub fn forget_deleted(&self, path: &Path) -> Result<()> {
        std::fs::remove_file(paths::thumbnail_in(&self.thumbnails, path)).ok();
        self.drop_set_aside(path)?;
        self.forget(path).map(|_| ())
    }

    fn oldest_on_disk(&self) -> Result<Vec<Clip>> {
        let mut clips = self.query(&ClipQuery {
            sort: ClipSort::Oldest,
            ..ClipQuery::default()
        })?;
        clips.retain(|clip| !matches!(Path::new(&clip.path).try_exists(), Ok(false)));
        Ok(clips)
    }

    pub fn total_bytes(&self) -> Result<u64> {
        let clips = self.oldest_on_disk()?;
        Ok(clips.iter().map(|clip| clip.size_bytes).sum())
    }

    pub fn over_quota(&self, quota_bytes: u64) -> Result<Vec<Clip>> {
        let oldest = self.oldest_on_disk()?;
        let total: u64 = oldest.iter().map(|clip| clip.size_bytes).sum();
        let mut excess = total.saturating_sub(quota_bytes);
        let mut victims = Vec::new();
        if excess == 0 {
            return Ok(victims);
        }
        let in_progress = self.in_progress()?;
        for clip in oldest {
            if excess == 0 {
                break;
            }
            if clip.favorite || in_progress.contains(Path::new(&clip.path)) {
                continue;
            }
            excess = excess.saturating_sub(clip.size_bytes);
            victims.push(clip);
        }
        Ok(victims)
    }

    pub fn apply_quota(&self, quota_bytes: u64) -> Result<QuotaOutcome> {
        let victims = self.over_quota(quota_bytes)?;
        let mut outcome = QuotaOutcome::default();
        for clip in victims {
            let path = PathBuf::from(&clip.path);
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    tracing::info!(path = %path.display(), "clip supprimé par le quota");
                    if let Err(error) = self.forget_deleted(&path) {
                        tracing::warn!(%error, path = %path.display(), "clip supprimé encore dans l'index");
                    }
                    outcome.deleted.push(clip);
                }
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "clip du quota non supprimé");
                    if error.kind() != ErrorKind::NotFound {
                        outcome.refused.push(clip);
                    }
                }
            }
        }
        Ok(outcome)
    }

    pub fn contains(&self, path: &Path) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM clips WHERE path = ?1",
                params![key(path)],
                |_| Ok(()),
            )
            .optional()
            .map_err(db_error)?
            .is_some()
            && self.under_root(path))
    }

    pub fn favorite(&self, path: &Path) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT favorite FROM clips WHERE path = ?1",
                params![key(path)],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?
            .unwrap_or(false))
    }
}

#[cfg(test)]
mod tests;

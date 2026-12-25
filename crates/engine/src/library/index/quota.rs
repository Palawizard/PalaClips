use std::time::{SystemTime, UNIX_EPOCH};

use super::scan::is_being_written;
use super::*;

#[derive(Debug)]
pub struct QuotaPlan {
    pub total_bytes: u64,
    pub deleted: Vec<Clip>,
    pub counted_ms: u64,
}

#[derive(Debug, Default)]
pub struct QuotaOutcome {
    pub deleted: Vec<Clip>,
    pub refused: Vec<Clip>,
}

const NAMED_IN_THE_LOG: usize = 20;

pub fn log_unseen(clips: &[Clip], why: &str) {
    if clips.is_empty() {
        return;
    }
    let named = clips.iter().take(NAMED_IN_THE_LOG).map(|clip| &clip.path);
    let named: Vec<_> = named.collect();
    tracing::warn!(count = clips.len(), clips = ?named, "{why}");
}

impl Library {
    // The size and the date of such a clip are not known yet.
    pub fn is_being_filled(&self) -> Result<bool> {
        let scan = Scan::of(&self.root)?;
        let ours = self.in_progress_if_known();
        let mut others = scan.files.iter().filter(|file| !ours.contains(&file.path));
        Ok(others.any(|file| is_being_written(&file.path)))
    }

    // The app just said that it kept this file: the quota does not take it before the next start.
    pub fn spare(&mut self, path: PathBuf) {
        self.spared.insert(path);
    }

    pub fn plan_quota(&self, quota_bytes: u64) -> Result<QuotaPlan> {
        let clips = self.oldest_on_disk()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let counted_ms = now.map_or(0, |since| since.as_millis() as u64);
        self.count(&clips, counted_ms)?;
        Ok(QuotaPlan {
            total_bytes: clips.iter().map(|clip| clip.size_bytes).sum(),
            deleted: self.over_quota(clips, quota_bytes)?,
            counted_ms,
        })
    }

    // None: the folder is over the quota, but holds clips that the plan agreed to never counted.
    pub fn apply_quota(&self, quota_bytes: u64, agreed_ms: u64) -> Result<Option<QuotaOutcome>> {
        let clips = self.oldest_on_disk()?;
        let uncounted = self.uncounted(agreed_ms)?;
        let mut surprise = clips.clone();
        surprise.retain(|clip| uncounted.contains(&clip.path));
        let victims = self.over_quota(clips, quota_bytes)?;
        if !surprise.is_empty() && !victims.is_empty() {
            log_unseen(&surprise, "clips jamais comptés par un aperçu du quota");
            return Ok(None);
        }
        let mut outcome = QuotaOutcome::default();
        if !victims.is_empty() && self.is_being_filled()? {
            tracing::info!("clip en cours d'écriture, quota pas encore appliqué");
            return Ok(Some(outcome));
        }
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
        Ok(Some(outcome))
    }

    fn oldest_on_disk(&self) -> Result<Vec<Clip>> {
        let mut clips = self.query(&ClipQuery {
            sort: ClipSort::Oldest,
            ..ClipQuery::default()
        })?;
        clips.retain(|clip| !matches!(Path::new(&clip.path).try_exists(), Ok(false)));
        Ok(clips)
    }

    fn over_quota(&self, oldest: Vec<Clip>, quota_bytes: u64) -> Result<Vec<Clip>> {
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
            let path = Path::new(&clip.path);
            if clip.favorite || in_progress.contains(path) || self.spared.contains(path) {
                continue;
            }
            excess = excess.saturating_sub(clip.size_bytes);
            victims.push(clip);
        }
        Ok(victims)
    }

    // The first plan that counted a clip is kept, unless a later one missed the clip or the clock went back.
    fn count(&self, on_disk: &[Clip], now_ms: u64) -> Result<()> {
        let on_disk: HashSet<&str> = on_disk.iter().map(|clip| clip.path.as_str()).collect();
        let change = self.conn.unchecked_transaction().map_err(db_error)?;
        for path in self.known()?.keys() {
            let counted_ms = on_disk.contains(path.as_str()).then_some(now_ms as i64);
            self.conn
                .execute(
                    "UPDATE clips SET counted_ms = CASE WHEN ?2 IS NOT NULL
                         THEN MIN(COALESCE(counted_ms, ?2), ?2) END WHERE path = ?1",
                    params![path, counted_ms],
                )
                .map_err(db_error)?;
        }
        change.commit().map_err(db_error)
    }

    // What was written since then is what the quota was agreed to for.
    fn uncounted(&self, agreed_ms: u64) -> Result<HashSet<String>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT path FROM clips
                 WHERE modified_ms < ?1 AND (counted_ms IS NULL OR counted_ms > ?1)",
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map([agreed_ms as i64], |row| row.get(0))
            .map_err(db_error)?;
        rows.collect::<rusqlite::Result<_>>().map_err(db_error)
    }

    // Same date and size: the same clip, maybe renamed or moved outside PalaClips.
    pub(super) fn counted_as(&self, file: &Scanned) -> Result<Option<i64>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT path, counted_ms FROM clips
                 WHERE modified_ms = ?1 AND size_bytes = ?2 AND counted_ms IS NOT NULL",
            )
            .map_err(db_error)?;
        let rows = statement
            .query_map(
                params![file.modified_ms as i64, file.size_bytes as i64],
                |row| Ok((row.get::<_, String>(0)?, row.get(1)?)),
            )
            .map_err(db_error)?;
        for row in rows {
            let (path, counted_ms) = row.map_err(db_error)?;
            if self.under_root(Path::new(&path)) {
                return Ok(Some(counted_ms));
            }
        }
        Ok(None)
    }
}

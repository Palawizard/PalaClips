use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use palaclips_engine::EngineError;
use palaclips_engine::events::Localized;
use palaclips_engine::library::{Clip, ClipQuery, clip_peaks, delete_for_good};
use serde::{Deserialize, Serialize};

use crate::actions::about_clips;
use crate::left_aside::LeftAside;
use crate::library::folder_unreachable;
use crate::{AppCore, explorer, internal_error};

#[derive(Debug)]
pub struct Listing {
    pub clips: Vec<Clip>,
    pub games: Vec<String>,
}

pub(crate) const CLIPBOARD_FAILED: &str = "clipboard_failed";
pub(crate) const COPY_KEPT: &str = "copy_kept";

// The clips the action was done for, and why the others were left aside.
pub type Done = (Vec<String>, LeftAside);

const NO_RECYCLE_BIN: &str = "no_recycle_bin";
const MAYBE_LOST: &str = "clip_maybe_lost";

#[derive(Debug, Default)]
pub struct Trashed {
    pub gone: Vec<String>,
    // Windows would have deleted these for good: they are still in the folder.
    pub without_bin: Vec<String>,
    // No longer in the folder, and Windows does not say that they are in the recycle bin.
    pub maybe_lost: Vec<String>,
    pub refused: LeftAside,
}

impl Trashed {
    // What asking to delete for good would not settle, each with its own clips.
    pub fn troubles_beside_the_question(&self, asked: &[String]) -> Vec<Localized> {
        let lost = (!self.maybe_lost.is_empty())
            .then(|| about_clips(&self.maybe_lost, &Localized::new(MAYBE_LOST)));
        let refused = self.refused.troubles(asked);
        lost.into_iter().chain(refused).collect()
    }

    pub fn kept_without_bin(&self) -> Option<Localized> {
        (!self.without_bin.is_empty())
            .then(|| about_clips(&self.without_bin, &Localized::new(NO_RECYCLE_BIN)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrackMix {
    pub volume: f32,
    pub mute: bool,
    pub solo: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipMix {
    pub tracks: Vec<TrackMix>,
    pub full_mix_chosen: bool,
}

// A drive that was unplugged hides the file without taking it away.
fn is_gone(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false)) && path.parent().is_some_and(Path::is_dir)
}

impl TrackMix {
    fn bounded(self) -> Self {
        Self {
            volume: if self.volume.is_finite() {
                self.volume.clamp(0.0, 1.0)
            } else {
                1.0
            },
            ..self
        }
    }
}

impl AppCore {
    pub(crate) fn known_clip(&self, path: &str) -> Result<PathBuf, Localized> {
        let path = PathBuf::from(path);
        let known = self.with_library(|library| library.contains(&path))?;
        if !known {
            return Err(Localized::new("clip_unknown"));
        }
        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => Ok(path),
            Err(error) if error.kind() != ErrorKind::NotFound && self.clips_root()?.is_dir() => {
                Err(Localized::new("clip_inaccessible").with("detail", error.to_string()))
            }
            _ => {
                self.library_changed(std::slice::from_ref(&path));
                Err(self.missing(&path))
            }
        }
    }

    pub(crate) fn missing(&self, path: &Path) -> Localized {
        let kept = self.with_library(|library| library.contains(path));
        match self.clips_root() {
            Ok(root) if kept.unwrap_or(false) && !root.is_dir() => folder_unreachable(&root),
            _ => Localized::new("file_missing"),
        }
    }

    pub fn list_clips(&self, query: &ClipQuery) -> Result<Vec<Clip>, Localized> {
        self.with_library(|library| library.query(query))
    }

    // A clip the filters hide has its neighbours in the whole library.
    pub fn clip_beside(
        &self,
        query: &ClipQuery,
        path: &str,
        step: isize,
    ) -> Result<Option<String>, Localized> {
        let place = |clips: &[Clip]| clips.iter().position(|clip| clip.path == path);
        let mut clips = self.list_clips(query)?;
        if place(&clips).is_none() {
            clips = self.list_clips(&ClipQuery {
                sort: query.sort,
                ..ClipQuery::default()
            })?;
        }
        let beside = place(&clips).and_then(|place| place.checked_add_signed(step));
        Ok(beside
            .and_then(|place| clips.get(place))
            .map(|clip| clip.path.clone()))
    }

    pub fn clip_games(&self) -> Result<Vec<String>, Localized> {
        self.with_library(|library| library.games())
    }

    pub fn clip_listing(&self, query: &ClipQuery) -> Result<Listing, Localized> {
        let clips = self.list_clips(query)?;
        let mut games = self.clip_games()?;
        // The last clip of the chosen game may be gone: the filter still has to show what it does.
        if let Some(game) = &query.game
            && !games.contains(game)
        {
            games.insert(0, game.clone());
        }
        Ok(Listing { clips, games })
    }

    // One clip that fails does not stop the others.
    fn for_each(
        &self,
        paths: Vec<String>,
        mut act: impl FnMut(&str) -> Result<(), Localized>,
    ) -> Done {
        let mut failed = LeftAside::default();
        let mut done = paths;
        done.retain(|path| match act(path) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(code = error.code, params = ?error.params, path, "action refused on a clip");
                failed.add(path, error);
                false
            }
        });
        (done, failed)
    }

    pub fn set_clips_favorite(&self, paths: Vec<String>, favorite: bool) -> Done {
        self.for_each(paths, |path| self.set_clip_favorite(path, favorite))
    }

    pub fn trash_clips(&self, paths: Vec<String>) -> Trashed {
        let mut trashed = Trashed::default();
        let (gone, _) = self.for_each(paths, |path| {
            self.trash_clip(path).inspect_err(|error| match error.code {
                NO_RECYCLE_BIN => trashed.without_bin.push(path.to_owned()),
                MAYBE_LOST => trashed.maybe_lost.push(path.to_owned()),
                _ => trashed.refused.add(path, error.clone()),
            })
        });
        Trashed { gone, ..trashed }
    }

    pub fn delete_clips_for_good(&self, paths: Vec<String>) -> Done {
        self.for_each(paths, |path| {
            let path = self.known_clip(path)?;
            delete_for_good(&path).map_err(|error| match error {
                EngineError::ClipBusy(_) => Localized::new("clip_in_use"),
                error => error.localized(),
            })?;
            self.forget_clip(&path);
            Ok(())
        })
    }

    pub fn get_clip(&self, path: &str) -> Result<Clip, Localized> {
        let path = self.known_clip(path)?;
        self.with_library(|library| library.clip(&path))?
            .ok_or_else(|| Localized::new("clip_unknown"))
    }

    pub fn clip_mix(&self, path: &str) -> Result<Option<ClipMix>, Localized> {
        let path = self.known_clip(path)?;
        let stored = self.with_library(|library| library.mix(&path))?;
        Ok(stored.and_then(|json| {
            serde_json::from_str(&json)
                .inspect_err(
                    |error| tracing::warn!(%error, clip = %path.display(), "saved mix can not be read"),
                )
                .ok()
        }))
    }

    pub fn set_clip_mix(&self, path: &str, mix: ClipMix) -> Result<(), Localized> {
        let path = self.known_clip(path)?;
        let mix = ClipMix {
            tracks: mix.tracks.into_iter().map(TrackMix::bounded).collect(),
            ..mix
        };
        let json = serde_json::to_string(&mix).map_err(|_| internal_error())?;
        self.with_library(|library| library.set_mix(&path, &json))
    }

    pub fn set_clip_favorite(&self, path: &str, favorite: bool) -> Result<(), Localized> {
        let path = self.known_clip(path)?;
        self.with_library(|library| library.set_favorite(&path, favorite))
    }

    pub fn rename_clip(&self, path: &str, name: &str) -> Result<Clip, Localized> {
        let path = self.known_clip(path)?;
        let renamed = self.with_library(|library| {
            let renamed = library.rename(&path, name)?;
            library.clip(&renamed)
        })?;
        self.emit_library(&[]);
        renamed.ok_or_else(|| Localized::new("clip_unknown"))
    }

    pub fn trash_clip(&self, path: &str) -> Result<(), Localized> {
        let path = self.known_clip(path)?;
        let Err(refused) = self.shell.recycle_or_refuse(&path) else {
            self.forget_clip(&path);
            return Ok(());
        };
        if !is_gone(&path) {
            return Err(refused.localized());
        }
        self.forget_clip(&path);
        Err(Localized::new(MAYBE_LOST))
    }

    // The file is gone whatever the index answers: its trouble is told on its own, and it is read again.
    fn forget_clip(&self, path: &PathBuf) {
        match self.with_library(|library| library.forget_deleted(path)) {
            Ok(()) => self.emit_library(std::slice::from_ref(path)),
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "deleted clip still in the index");
                self.library_changed(std::slice::from_ref(path));
            }
        }
    }

    pub fn reveal_clip(&self, path: &str) -> Result<(), Localized> {
        let path = self.known_clip(path)?;
        explorer::reveal(&path)
    }

    pub fn clip_peaks(
        &self,
        path: &str,
        track: usize,
        cancel: &AtomicBool,
    ) -> Result<Option<Vec<u8>>, Localized> {
        let path = self.known_clip(path)?;
        Ok(clip_peaks(&path, track, cancel)?)
    }

    pub fn copy_clip(&self, path: &str) -> Result<(), Localized> {
        self.copy_clips(&[path.to_owned()])
    }

    pub fn copy_clips(&self, paths: &[String]) -> Result<(), Localized> {
        Ok(self.shell.copy_files(&self.clip_files(paths)?)?)
    }

    pub fn clip_files(&self, paths: &[String]) -> Result<Vec<PathBuf>, Localized> {
        match paths {
            [path] => Ok(vec![self.known_clip(path)?]),
            _ => self.known_clips(paths),
        }
    }

    // The files may have left since they were shown: the clipboard would keep dead paths.
    pub(crate) fn copy_written(&self, paths: &[PathBuf]) -> Result<(), Localized> {
        match paths.iter().find(|path| !path.is_file()) {
            Some(gone) => Err(self.missing(gone)),
            None => Ok(self.shell.copy_files(paths)?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TestApp, write_clip};

    fn code<T: std::fmt::Debug>(result: Result<T, Localized>) -> String {
        result.expect_err("refused").code.to_string()
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_clip_the_recycle_bin_refuses_stays_in_the_library() {
        let app = TestApp::new("recycle-refused");
        let clip = app.clip("kept");
        app.core.open_library().expect("library");
        app.shell.refuse_recycle();
        assert_eq!(code(app.core.trash_clip(&text(&clip))), "no_recycle_bin");
        assert!(clip.exists());
        assert_eq!(
            app.core.get_clip(&text(&clip)).expect("clip").path,
            text(&clip)
        );
        assert!(app.shell.removed_clips().is_empty());
    }

    #[test]
    fn a_clip_that_windows_took_away_without_the_recycle_bin_leaves_the_library() {
        let app = TestApp::new("recycle-lost");
        let (clip, kept) = (app.clip("lost"), app.clip("kept"));
        app.core.open_library().expect("library");
        app.shell.lose_when_recycled();
        app.shell.clear();
        let asked = vec![text(&clip)];
        let trashed = app.core.trash_clips(asked.clone());
        let [trouble] = &trashed.troubles_beside_the_question(&asked)[..] else {
            panic!("{trashed:?}");
        };
        assert_eq!(trouble.params["clip"], "app-core-lost.mp4");
        assert_eq!(trouble.params["reason"]["code"], "clip_maybe_lost");
        assert!(!clip.exists() && trashed.without_bin.is_empty());
        assert_eq!(app.shell.removed_clips(), [text(&clip)]);
        assert_eq!(code(app.core.get_clip(&text(&clip))), "clip_unknown");
        assert!(app.core.get_clip(&text(&kept)).is_ok());
    }

    #[test]
    fn clips_that_may_be_lost_are_told_first_and_counted() {
        let app = TestApp::new("recycle-lost-many");
        let clips = ["a", "b", "c"].map(|name| text(&app.clip(name)));
        app.core.open_library().expect("library");
        app.shell.lose_when_recycled();
        let asked = [vec!["C:/elsewhere.mp4".to_owned()], clips.to_vec()].concat();
        let trashed = app.core.trash_clips(asked.clone());
        assert_eq!(trashed.maybe_lost, clips);
        let [lost, refused] = &trashed.troubles_beside_the_question(&asked)[..] else {
            panic!("{trashed:?}");
        };
        assert_eq!(lost.params["clip"], "app-core-a.mp4");
        assert_eq!(lost.params["others"], 2);
        assert_eq!(lost.params["reason"]["code"], "clip_maybe_lost");
        assert_eq!(refused.code, "clip_failed");
        assert_eq!(refused.params["clip"], "elsewhere.mp4");
        assert_eq!(refused.params["reason"]["code"], "clip_unknown");
    }

    #[test]
    fn a_drive_unplugged_while_a_clip_is_trashed_loses_nothing() {
        let app = TestApp::new("recycle-unplugged");
        let clip = app.clip("kept");
        app.core.open_library().expect("library");
        app.core
            .set_clip_favorite(&text(&clip), true)
            .expect("star");
        app.stop_watching();
        app.shell.unplug_when_recycled(&app.clips_dir());
        assert_eq!(code(app.core.trash_clip(&text(&clip))), "not_recycled");
        assert!(!clip.exists());
        app.find_clips_dir();
        assert!(app.core.get_clip(&text(&clip)).expect("clip").favorite);
    }

    fn reasons(refusals: &LeftAside) -> Vec<serde_json::Value> {
        let troubles = refusals.troubles(&[]).into_iter();
        troubles
            .map(|told| told.params["reason"]["code"].clone())
            .collect()
    }

    #[test]
    fn clips_not_deleted_for_different_reasons_keep_each_their_own() {
        let app = TestApp::new("delete-apart");
        let clip = app.clip("held");
        app.core.open_library().expect("library");
        let held = crate::testing::hold(&clip);
        let asked = vec!["C:/elsewhere.mp4".to_owned(), text(&clip)];
        let (gone, refused) = app.core.delete_clips_for_good(asked);
        drop(held);
        assert!(gone.is_empty());
        assert_eq!(reasons(&refused), ["clip_unknown", "clip_in_use"]);
    }

    #[test]
    fn a_clip_open_elsewhere_is_not_deleted() {
        let app = TestApp::new("delete-held");
        let clip = app.clip("held");
        app.core.open_library().expect("library");
        let held = crate::testing::hold(&clip);
        let (gone, error) = app.core.delete_clips_for_good(vec![text(&clip)]);
        drop(held);
        assert_eq!(reasons(&error), ["clip_in_use"]);
        assert!(gone.is_empty() && clip.exists());
        assert!(app.core.get_clip(&text(&clip)).is_ok());
    }

    #[test]
    fn a_clip_without_a_recycle_bin_is_deleted_for_good_only_when_asked() {
        let app = TestApp::new("delete-for-good");
        let (clip, kept) = (app.clip("deleted"), app.clip("kept"));
        app.core.open_library().expect("library");
        app.shell.refuse_recycle();
        app.shell.clear();
        let stranger = "C:/elsewhere.mp4".to_owned();
        let trashed = app.core.trash_clips(vec![text(&clip), stranger.clone()]);
        assert_eq!(trashed.without_bin, [text(&clip)]);
        assert_eq!(reasons(&trashed.refused), ["clip_unknown"]);
        assert!(trashed.gone.is_empty() && clip.exists());

        let asked = vec![text(&clip), stranger];
        let (gone, error) = app.core.delete_clips_for_good(asked);
        assert_eq!(gone, [text(&clip)]);
        assert_eq!(reasons(&error), ["clip_unknown"]);
        assert!(!clip.exists() && kept.exists());
        assert_eq!(app.shell.removed_clips(), [text(&clip)]);
        assert!(app.shell.recycled().is_empty());
        assert_eq!(code(app.core.get_clip(&text(&clip))), "clip_unknown");
    }

    #[test]
    fn only_clips_of_the_library_can_be_read_or_changed() {
        let app = TestApp::new("known-clips");
        let clip = app.clip("known");
        let stranger = app.dir.join("stranger.mp4");
        write_clip(&stranger);
        app.core.open_library().expect("library");

        assert_eq!(
            app.core.get_clip(&text(&clip)).expect("clip").path,
            text(&clip)
        );
        let outside = text(&stranger);
        assert_eq!(code(app.core.get_clip(&outside)), "clip_unknown");
        assert_eq!(code(app.core.trash_clip(&outside)), "clip_unknown");
        assert_eq!(code(app.core.rename_clip(&outside, "mine")), "clip_unknown");
        assert_eq!(code(app.core.copy_clip(&outside)), "clip_unknown");
        assert_eq!(code(app.core.reveal_clip(&outside)), "clip_unknown");
        assert_eq!(code(app.core.clip_mix(&outside)), "clip_unknown");
        let mix = ClipMix {
            tracks: Vec::new(),
            full_mix_chosen: false,
        };
        assert_eq!(code(app.core.set_clip_mix(&outside, mix)), "clip_unknown");
        assert_eq!(
            code(app.core.set_clip_favorite(&outside, true)),
            "clip_unknown"
        );
        assert!(stranger.exists());
    }

    #[test]
    fn a_trashed_clip_goes_to_the_recycle_bin_and_leaves_the_library() {
        let app = TestApp::new("trashed");
        let (clip, kept) = (app.clip("trashed"), app.clip("kept"));
        app.core.open_library().expect("library");
        app.shell.clear();
        app.core.trash_clip(&text(&clip)).expect("trash");
        assert_eq!(app.shell.recycled(), std::slice::from_ref(&clip));
        assert_eq!(app.shell.removed_clips(), [text(&clip)]);
        assert_eq!(code(app.core.get_clip(&text(&clip))), "clip_unknown");
        assert!(app.core.get_clip(&text(&kept)).is_ok());
    }

    #[test]
    fn clips_are_copied_together_or_not_at_all() {
        let app = TestApp::new("copied");
        let (first, second) = (app.clip("first"), app.clip("second"));
        let stranger = app.dir.join("stranger.mp4");
        write_clip(&stranger);
        app.core.open_library().expect("library");
        let mixed = [text(&first), text(&stranger)];
        let refused = app.core.copy_clips(&mixed).expect_err("stranger");
        assert_eq!(refused.params["clip"], "stranger.mp4");
        assert_eq!(refused.params["reason"]["code"], "clip_unknown");
        assert!(app.shell.copied().is_empty());
        let known = [text(&first), text(&second)];
        app.core.copy_clips(&known).expect("copy");
        assert_eq!(app.shell.copied(), [vec![first, second]]);
    }

    #[test]
    fn a_path_that_climbs_out_of_the_clips_folder_is_refused() {
        let app = TestApp::new("climbing-path");
        let clip = app.clip("inside");
        let stranger = app.dir.join("stranger.mp4");
        write_clip(&stranger);
        app.core.open_library().expect("library");
        let climbing = app
            .clips_dir()
            .join("Jeu")
            .join("..")
            .join("..")
            .join("stranger.mp4");
        assert!(climbing.exists());
        assert_eq!(code(app.core.get_clip(&text(&climbing))), "clip_unknown");
        let roundabout = app
            .clips_dir()
            .join("Jeu")
            .join("..")
            .join("Jeu")
            .join("app-core-inside.mp4");
        assert_eq!(roundabout.canonicalize().ok(), clip.canonicalize().ok());
        assert_eq!(code(app.core.get_clip(&text(&roundabout))), "clip_unknown");
    }

    #[test]
    fn the_sound_of_a_clip_is_read_in_place_and_only_in_the_library() {
        let app = TestApp::new("clip-peaks");
        let clip = app.clip("clip-peaks");
        let stranger = app.dir.join("stranger.mp4");
        write_clip(&stranger);
        app.core.open_library().expect("library");
        let read = |path: &Path, track| {
            app.core
                .clip_peaks(&text(path), track, &AtomicBool::new(false))
        };
        let peaks = read(&clip, 0).expect("peaks").expect("track");
        assert!(peaks.iter().any(|peak| *peak > 0));
        assert_eq!(read(&clip, 1), Ok(None), "the clip has one track");
        assert_eq!(code(read(&stranger, 0)), "clip_unknown");
        std::fs::remove_file(&clip).expect("remove");
        assert_eq!(code(read(&clip, 0)), "file_missing");
    }

    #[test]
    fn a_clip_windows_refuses_to_open_is_not_announced_as_deleted() {
        let app = TestApp::new("inaccessible");
        app.clip("listed");
        app.core.open_library().expect("library");
        let refused = app.clips_dir().join("Jeu").join("refused?.mp4");
        rusqlite::Connection::open(app.dir.join("library.db"))
            .and_then(|db| db.execute("UPDATE clips SET path = ?1", [text(&refused)]))
            .expect("change the path");
        app.shell.clear();
        assert_eq!(
            code(app.core.get_clip(&text(&refused))),
            "clip_inaccessible"
        );
        assert!(app.shell.removed_clips().is_empty());
        let listed = app.core.list_clips(&ClipQuery::default()).expect("clips");
        assert_eq!(listed.len(), 1);
    }

    #[test]
    fn a_clip_hidden_by_the_filters_has_its_neighbours_in_the_whole_library() {
        let app = TestApp::new("clips-beside");
        for name in ["first", "second", "third"] {
            app.clip(name);
        }
        app.open_library();
        let whole = ClipQuery::default();
        let clips = app.core.list_clips(&whole).expect("clips");
        let path = |index: usize| clips[index].path.clone();
        app.core.set_clip_favorite(&path(0), true).expect("first");
        app.core.set_clip_favorite(&path(2), true).expect("third");
        let favorites = ClipQuery {
            favorites: true,
            ..ClipQuery::default()
        };
        let beside = |query, index, step| {
            let beside = app.core.clip_beside(query, &path(index), step);
            beside.expect("beside")
        };
        assert_eq!(beside(&whole, 0, 1), Some(path(1)));
        assert_eq!(beside(&favorites, 0, 1), Some(path(2)));
        assert_eq!(beside(&favorites, 1, 1), Some(path(2)));
        assert_eq!(beside(&whole, 0, -1), None);
        assert_eq!(beside(&whole, 2, 1), None);
    }

    #[test]
    fn a_clip_deleted_outside_the_app_leaves_the_library() {
        let app = TestApp::new("vanished");
        let clip = app.clip("vanished");
        app.core.open_library().expect("library");
        app.stop_watching();
        std::fs::remove_file(&clip).expect("remove");
        app.shell.clear();
        assert_eq!(code(app.core.get_clip(&text(&clip))), "file_missing");
        assert_eq!(app.shell.removed_clips(), [text(&clip)]);
        assert_eq!(code(app.core.get_clip(&text(&clip))), "clip_unknown");
    }

    #[test]
    fn a_renamed_clip_keeps_its_favorite_and_its_mix() {
        let app = TestApp::new("renamed");
        let clip = app.clip("before");
        app.core.open_library().expect("library");
        let mix = ClipMix {
            tracks: vec![TrackMix {
                volume: 4.0,
                mute: true,
                solo: false,
            }],
            full_mix_chosen: true,
        };
        app.core
            .set_clip_mix(&text(&clip), mix.clone())
            .expect("mix");
        app.core
            .set_clip_favorite(&text(&clip), true)
            .expect("favorite");
        let renamed = app
            .core
            .rename_clip(&text(&clip), "app-core-after")
            .expect("rename");
        assert_eq!(renamed.name, "app-core-after");
        let renamed = renamed.path;
        assert!(app.core.get_clip(&renamed).expect("clip").favorite);
        let stored = app.core.clip_mix(&renamed).expect("read").expect("mix");
        assert!((stored.tracks[0].volume - 1.0).abs() < f32::EPSILON);
        assert!(stored.tracks[0].mute && stored.full_mix_chosen);
    }

    #[test]
    fn a_stored_track_volume_stays_between_silence_and_full() {
        let mix = |volume| TrackMix {
            volume,
            mute: false,
            solo: true,
        };
        assert_eq!(mix(3.0).bounded().volume, 1.0);
        assert_eq!(mix(-1.0).bounded().volume, 0.0);
        assert_eq!(mix(f32::NAN).bounded().volume, 1.0);
        assert!(mix(0.4).bounded().solo);
    }
}

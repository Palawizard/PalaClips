use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use palaclips_engine::events::Localized;
use palaclips_engine::library::{Clip, ClipQuery, TrackCache, TrackFile, clip_peaks, track_peaks};
use serde::{Deserialize, Serialize};

use crate::library::folder_unreachable;
use crate::{AppCore, explorer, internal_error};

const TRACK_CACHE_BYTES: u64 = 2_000_000_000;

#[derive(Debug)]
pub struct Listing {
    pub clips: Vec<Clip>,
    pub games: Vec<String>,
}

// The clips the action was done for, and the first reason why another one was left aside.
pub type Done = (Vec<String>, Option<Localized>);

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
    fn for_each(&self, paths: Vec<String>, act: impl Fn(&str) -> Result<(), Localized>) -> Done {
        let mut failed = None;
        let mut done = paths;
        done.retain(|path| match act(path) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(code = error.code, params = ?error.params, path, "action refusée sur un clip");
                failed.get_or_insert(error);
                false
            }
        });
        (done, failed)
    }

    pub fn set_clips_favorite(&self, paths: Vec<String>, favorite: bool) -> Done {
        self.for_each(paths, |path| self.set_clip_favorite(path, favorite))
    }

    pub fn trash_clips(&self, paths: Vec<String>) -> Done {
        self.for_each(paths, |path| self.trash_clip(path))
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
                    |error| tracing::warn!(%error, clip = %path.display(), "mixage enregistré illisible"),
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
        self.shell.recycle(&path)?;
        self.with_library(|library| library.forget_deleted(&path))?;
        self.emit_library(std::slice::from_ref(&path));
        Ok(())
    }

    pub fn reveal_clip(&self, path: &str) -> Result<(), Localized> {
        let path = self.known_clip(path)?;
        explorer::reveal(&path)
    }

    pub fn prepare_player(&self, path: &str) -> Result<Vec<TrackFile>, Localized> {
        let path = self.known_clip(path)?;
        let cache = self.track_cache()?;
        let _extracting = self.extracting.lock().map_err(|_| internal_error())?;
        Ok(cache.tracks(&path)?)
    }

    pub fn track_peaks(&self, path: &str) -> Result<Vec<u8>, Localized> {
        let path = PathBuf::from(path);
        if climbs(&path) || !path.starts_with(self.track_cache()?.dir()) {
            return Err(Localized::new("clip_unknown"));
        }
        Ok(track_peaks(&path)?)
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
        let paths: Result<Vec<_>, _> = paths.iter().map(|path| self.known_clip(path)).collect();
        Ok(self.shell.copy_files(&paths?)?)
    }

    fn track_cache(&self) -> Result<TrackCache, Localized> {
        let mut cache = self.track_cache.lock().map_err(|_| internal_error())?;
        if cache.is_none() {
            *cache = Some(TrackCache::new(
                self.paths.track_cache()?,
                TRACK_CACHE_BYTES,
            ));
        }
        cache.clone().ok_or_else(internal_error)
    }

    pub(crate) fn may_serve(&self, path: &Path) -> bool {
        if climbs(path) {
            return false;
        }
        let cached = self
            .track_cache()
            .is_ok_and(|cache| path.starts_with(cache.dir()));
        cached
            || self
                .with_library(|library| library.contains(path))
                .inspect_err(
                    |error| tracing::warn!(%error, file = %path.display(), "fichier non servi"),
                )
                .unwrap_or(false)
    }
}

fn climbs(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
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
        assert_eq!(code(app.core.trash_clip(&text(&clip))), "disk_error");
        assert!(clip.exists());
        assert_eq!(
            app.core.get_clip(&text(&clip)).expect("clip").path,
            text(&clip)
        );
        assert!(app.shell.removed_clips().is_empty());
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
        assert!(app.core.may_serve(&clip));
        assert!(!app.core.may_serve(&stranger));
        let outside = text(&stranger);
        assert_eq!(code(app.core.get_clip(&outside)), "clip_unknown");
        assert_eq!(code(app.core.trash_clip(&outside)), "clip_unknown");
        assert_eq!(code(app.core.rename_clip(&outside, "mine")), "clip_unknown");
        assert_eq!(code(app.core.prepare_player(&outside)), "clip_unknown");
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
        assert_eq!(code(app.core.copy_clips(&mixed)), "clip_unknown");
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
        assert!(!app.core.may_serve(&climbing));
        assert_eq!(code(app.core.get_clip(&text(&climbing))), "clip_unknown");
        let roundabout = app
            .clips_dir()
            .join("Jeu")
            .join("..")
            .join("Jeu")
            .join("app-core-inside.mp4");
        assert_eq!(roundabout.canonicalize().ok(), clip.canonicalize().ok());
        assert!(!app.core.may_serve(&roundabout));
    }

    #[test]
    fn peaks_are_only_read_from_the_track_cache() {
        let app = TestApp::new("peaks");
        let clip = app.clip("peaks");
        app.core.open_library().expect("library");
        assert_eq!(code(app.core.track_peaks(&text(&clip))), "clip_unknown");
        let cache = app.dir.join("tracks");
        let climbing = cache
            .join("..")
            .join("clips")
            .join("Jeu")
            .join("app-core-peaks.mp4");
        assert_eq!(code(app.core.track_peaks(&text(&climbing))), "clip_unknown");
        assert!(!app.core.may_serve(&climbing));
        assert!(app.core.may_serve(&cache.join("track.m4a")));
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
        assert!(!app.dir.join("tracks").exists());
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
    fn a_clip_deleted_outside_the_app_leaves_the_library() {
        let app = TestApp::new("vanished");
        let clip = app.clip("vanished");
        app.core.open_library().expect("library");
        *app.core.library_watch.lock().expect("watch") = None;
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

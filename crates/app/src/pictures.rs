use std::collections::HashMap;
use std::panic::catch_unwind;

use palaclips_engine::library::{Clip, ClipSummary};
use slint::Image;

use crate::icons::Pixels;

const BATCH: usize = 8;

type Key = (String, u64);
pub type Batch = Vec<(Key, Option<Pixels>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    key: Key,
    file: Option<String>,
}

impl From<&Clip> for Thumbnail {
    fn from(clip: &Clip) -> Self {
        Self {
            key: (clip.path.clone(), clip.modified_ms),
            file: clip.thumbnail.clone(),
        }
    }
}

impl From<&ClipSummary> for Thumbnail {
    fn from(clip: &ClipSummary) -> Self {
        Self {
            key: (clip.path.clone(), clip.modified_ms),
            file: clip.thumbnail.clone(),
        }
    }
}

impl Thumbnail {
    pub fn of_video(path: &str, file: Option<String>) -> Self {
        Self {
            key: (path.to_owned(), 0),
            file,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    key: Key,
    file: String,
}

#[derive(Debug, Default)]
pub struct Picture {
    pub image: Image,
    pub waits: bool,
}

// Only the cards that exist have their picture in memory.
#[derive(Default)]
pub struct Pictures {
    images: HashMap<Key, Image>,
    asked: Vec<Key>,
}

impl Pictures {
    // A clip put in the folder by hand gets its thumbnail later: nothing is awaited until then.
    pub fn of(&self, thumbnail: &Thumbnail) -> Picture {
        let image = self.images.get(&thumbnail.key);
        Picture {
            waits: image.is_none() && thumbnail.file.is_some(),
            image: image.cloned().unwrap_or_default(),
        }
    }

    pub fn keep_only(&mut self, shown: &[Thumbnail]) {
        self.images
            .retain(|key, _| shown.iter().any(|thumbnail| thumbnail.key == *key));
    }

    // One batch at a time: what left the window in the meantime is not read for nothing.
    pub fn next_batch(&mut self, shown: &[Thumbnail]) -> Vec<Wanted> {
        if !self.asked.is_empty() {
            return Vec::new();
        }
        let missing = shown
            .iter()
            .filter(|thumbnail| !self.images.contains_key(&thumbnail.key));
        let batch: Vec<Wanted> = missing
            .filter_map(|thumbnail| {
                Some(Wanted {
                    key: thumbnail.key.clone(),
                    file: thumbnail.file.clone()?,
                })
            })
            .take(BATCH)
            .collect();
        self.asked = batch.iter().map(|wanted| wanted.key.clone()).collect();
        batch
    }

    // What could not be read, or was left without an answer, is kept empty: it is not read again at each move.
    pub fn read(&mut self, batch: Batch) {
        let asked = std::mem::take(&mut self.asked);
        let unanswered = asked
            .into_iter()
            .filter(|key| batch.iter().all(|(read, _)| read != key));
        for key in unanswered {
            tracing::warn!(clip = key.0, "vignette restée sans réponse");
            self.images.insert(key, Image::default());
        }
        let images = batch
            .into_iter()
            .map(|(key, pixels)| (key, pixels.map(Image::from_rgba8).unwrap_or_default()));
        self.images.extend(images);
    }

    pub fn renamed(&mut self, old: &str, new: &str) {
        let known = self.images.keys().find(|(path, _)| path == old).cloned();
        if let Some(image) = known.as_ref().and_then(|key| self.images.remove(key)) {
            let modified_ms = known.map_or(0, |(_, modified_ms)| modified_ms);
            self.images.insert((new.to_owned(), modified_ms), image);
        }
    }

    pub fn forget_the_unreadable(&mut self) {
        self.images.retain(|_, image| image.size().width > 0);
    }

    pub fn forget(&mut self) {
        self.images.clear();
    }
}

pub fn read_batch(batch: Vec<Wanted>) -> Batch {
    read_with(batch, picture_in)
}

// One picture that can not be read must not take the others of its batch with it.
fn read_with(batch: Vec<Wanted>, read: fn(&str) -> Option<Pixels>) -> Batch {
    let pictures = batch.into_iter().map(|wanted| {
        let pixels = catch_unwind(|| read(&wanted.file)).unwrap_or_else(|_| {
            tracing::error!(clip = wanted.key.0, "lecture de la vignette interrompue");
            None
        });
        (wanted.key, pixels)
    });
    pictures.collect()
}

fn picture_in(file: &str) -> Option<Pixels> {
    let read = std::fs::read(file).map_err(|error| error.to_string());
    let image = read.and_then(|bytes| {
        Image::load_from_data(&bytes, Some("jpg")).map_err(|error| error.to_string())
    });
    match image {
        Ok(image) => image.to_rgba8(),
        Err(error) => {
            tracing::warn!(%error, path = file, "vignette illisible");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::{Scratch, TestApp};
    use palaclips_engine::library::thumbnail_from_file;

    use super::*;

    fn thumbnail(name: &str, modified_ms: u64) -> Thumbnail {
        Thumbnail {
            key: (name.to_owned(), modified_ms),
            file: Some(format!("{name}.jpg")),
        }
    }

    fn read(batch: Vec<Wanted>) -> Batch {
        read_with(batch, |_| Some(Pixels::new(16, 9)))
    }

    fn width(pictures: &Pictures, thumbnail: &Thumbnail) -> (u32, bool) {
        let picture = pictures.of(thumbnail);
        (picture.image.size().width, picture.waits)
    }

    #[test]
    fn pictures_are_read_by_batches_and_forgotten_with_their_cards() {
        let shown: Vec<Thumbnail> = (0..10).map(|at| thumbnail(&at.to_string(), at)).collect();
        let mut pictures = Pictures::default();
        assert_eq!(width(&pictures, &shown[0]), (0, true));
        let batch = pictures.next_batch(&shown);
        assert_eq!(batch.len(), BATCH);
        assert_eq!(pictures.next_batch(&shown), [], "asked twice");
        pictures.read(read(batch));
        assert_eq!(pictures.next_batch(&shown).len(), 2);
        pictures.read(Vec::new());
        pictures.keep_only(&shown[..1]);
        assert_eq!(width(&pictures, &shown[0]), (16, false));
        assert_eq!(width(&pictures, &shown[1]), (0, true));
    }

    #[test]
    fn only_a_changed_clip_has_its_picture_read_again() {
        let mut pictures = Pictures::default();
        let batch = pictures.next_batch(&[thumbnail("a", 1)]);
        pictures.read(read(batch));
        assert_eq!(pictures.next_batch(&[thumbnail("a", 1)]), []);
        let changed = [thumbnail("a", 2)];
        pictures.keep_only(&changed);
        assert_eq!(pictures.next_batch(&changed).len(), 1);
    }

    #[test]
    fn a_picture_that_does_not_exist_yet_is_read_once_it_does() {
        let mut pictures = Pictures::default();
        let without = Thumbnail {
            file: None,
            ..thumbnail("a", 1)
        };
        assert_eq!(pictures.next_batch(std::slice::from_ref(&without)), []);
        assert_eq!(width(&pictures, &without), (0, false));
        let batch = pictures.next_batch(&[thumbnail("a", 1)]);
        pictures.read(read(batch));
        assert_eq!(width(&pictures, &thumbnail("a", 1)), (16, false));
    }

    #[test]
    fn an_unreadable_picture_is_not_read_again() {
        let shown = [thumbnail("a", 1)];
        let mut pictures = Pictures::default();
        let batch = pictures.next_batch(&shown);
        pictures.read(read_with(batch, |_| None));
        assert_eq!(width(&pictures, &shown[0]), (0, false));
        assert_eq!(pictures.next_batch(&shown), []);
    }

    #[test]
    fn a_read_that_answers_nothing_is_not_asked_again() {
        let shown = [thumbnail("a", 1), thumbnail("b", 2)];
        let mut pictures = Pictures::default();
        assert_eq!(pictures.next_batch(&shown[..1]).len(), 1);
        pictures.read(Vec::new());
        assert_eq!(width(&pictures, &shown[0]), (0, false));
        let next = pictures.next_batch(&shown);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].key, shown[1].key);
    }

    #[test]
    fn a_renamed_clip_keeps_its_picture() {
        let mut pictures = Pictures::default();
        let batch = pictures.next_batch(&[thumbnail("old", 1)]);
        pictures.read(read(batch));
        pictures.renamed("old", "new");
        assert_eq!(width(&pictures, &thumbnail("new", 1)), (16, false));
        assert_eq!(width(&pictures, &thumbnail("old", 1)), (0, true));
    }

    #[test]
    fn a_picture_whose_read_breaks_does_not_take_the_others_with_it() {
        let shown = ["a", "broken", "c"].map(|name| thumbnail(name, 1));
        let batch = Pictures::default().next_batch(&shown);
        let read = read_with(batch, |file| {
            assert_ne!(file, "broken.jpg", "read");
            Some(Pixels::new(1, 1))
        });
        let kept: Vec<(&str, bool)> = read
            .iter()
            .map(|(key, pixels)| (key.0.as_str(), pixels.is_some()))
            .collect();
        assert_eq!(kept, [("a", true), ("broken", false), ("c", true)]);
    }

    #[test]
    fn a_thumbnail_is_read_or_left_empty() {
        let app = TestApp::new("pictures-thumbnail");
        let dir = Scratch::new("pictures-thumbnail-file");
        let file = dir.join("thumbnail.jpg");
        thumbnail_from_file(&app.video_clip("clip"), &file).expect("thumbnail");
        let read = || picture_in(&file.to_string_lossy());
        let pixels = read().expect("pixels");
        assert!(pixels.width() > 0 && pixels.height() > 0);
        std::fs::write(&file, b"not a picture").expect("write");
        assert!(read().is_none());
        std::fs::remove_file(&file).expect("remove");
        assert!(read().is_none());
    }
}

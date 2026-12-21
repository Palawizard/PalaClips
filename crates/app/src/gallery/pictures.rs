use std::collections::HashMap;

use palaclips_engine::library::Clip;
use slint::Image;

use crate::icons::Pixels;

const BATCH: usize = 8;

type Key = (String, u64);
pub type Batch = Vec<(Key, Option<Pixels>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub key: Key,
    pub thumbnail: Option<String>,
}

// Only the cards that exist have their picture in memory.
#[derive(Default)]
pub struct Pictures {
    images: HashMap<Key, Image>,
    asked: Vec<Key>,
}

fn key(clip: &Clip) -> Key {
    (clip.path.clone(), clip.modified_ms)
}

impl Pictures {
    pub fn get(&self, clip: &Clip) -> Option<&Image> {
        self.images.get(&key(clip))
    }

    pub fn keep_only(&mut self, clips: &[&Clip]) {
        let kept: Vec<Key> = clips.iter().map(|clip| key(clip)).collect();
        self.images.retain(|key, _| kept.contains(key));
    }

    // One batch at a time: what left the window in the meantime is not read for nothing.
    pub fn next_batch(&mut self, clips: &[&Clip]) -> Vec<Wanted> {
        if !self.asked.is_empty() {
            return Vec::new();
        }
        let missing = clips.iter().filter(|clip| self.get(clip).is_none());
        let batch: Vec<Wanted> = missing
            .take(BATCH)
            .map(|clip| Wanted {
                key: key(clip),
                thumbnail: clip.thumbnail.clone(),
            })
            .collect();
        self.asked = batch.iter().map(|wanted| wanted.key.clone()).collect();
        batch
    }

    // An unreadable picture is kept empty, so that it is not read again at each move.
    // A read that failed as a whole answers nothing: what it was asked for is unreadable too.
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

    pub fn renamed(&mut self, old: &str, new: &str, modified_ms: u64) {
        if let Some(image) = self.images.remove(&(old.to_owned(), modified_ms)) {
            self.images.insert((new.to_owned(), modified_ms), image);
        }
    }

    pub fn forget(&mut self) {
        self.images.clear();
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::listed_clip;

    use super::*;

    #[test]
    fn pictures_are_read_by_batches_and_forgotten_with_their_cards() {
        let clips: Vec<Clip> = (0..10u64)
            .map(|index| listed_clip(&index.to_string(), index))
            .collect();
        let shown: Vec<&Clip> = clips.iter().collect();
        let mut pictures = Pictures::default();
        let batch = pictures.next_batch(&shown);
        assert_eq!(batch.len(), BATCH);
        assert_eq!(pictures.next_batch(&shown), [], "asked twice");
        let read = batch
            .into_iter()
            .map(|wanted| (wanted.key, Some(Pixels::new(16, 9))));
        pictures.read(read.collect());
        assert_eq!(pictures.next_batch(&shown).len(), 2);
        pictures.read(Vec::new());
        pictures.keep_only(&shown[..1]);
        assert!(pictures.get(shown[0]).is_some());
        assert!(pictures.get(shown[1]).is_none());
    }

    #[test]
    fn an_unreadable_picture_is_not_read_again() {
        let clip = listed_clip("a", 1);
        let mut pictures = Pictures::default();
        let batch = pictures.next_batch(&[&clip]);
        pictures.read(batch.into_iter().map(|wanted| (wanted.key, None)).collect());
        assert_eq!(pictures.get(&clip).map(|image| image.size().width), Some(0));
        assert_eq!(pictures.next_batch(&[&clip]), []);
    }

    #[test]
    fn a_read_that_answers_nothing_is_not_asked_again() {
        let (first, second) = (listed_clip("a", 1), listed_clip("b", 2));
        let mut pictures = Pictures::default();
        assert_eq!(pictures.next_batch(&[&first]).len(), 1);
        pictures.read(Vec::new());
        assert_eq!(
            pictures.get(&first).map(|image| image.size().width),
            Some(0)
        );
        let next = pictures.next_batch(&[&first, &second]);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].key, key(&second));
    }

    #[test]
    fn a_renamed_clip_keeps_its_picture() {
        let (old, new) = (listed_clip("old", 1), listed_clip("new", 1));
        let mut pictures = Pictures::default();
        pictures.read(vec![(key(&old), Some(Pixels::new(16, 9)))]);
        pictures.renamed(&old.path, &new.path, 1);
        assert!(pictures.get(&new).is_some() && pictures.get(&old).is_none());
    }
}

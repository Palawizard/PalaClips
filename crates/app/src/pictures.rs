use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::panic::catch_unwind;
use std::rc::Rc;

use palaclips_engine::library::{Clip, ClipSummary};
use slint::Image;

use crate::icons::Pixels;
use crate::window;
use crate::worker::Worker;

const BATCH: usize = 8;

// The date and the size: an extract that replaces its clip keeps the path and the date.
type Stamp = (u64, u64);
type Key = (String, Stamp);
pub type Batch = Vec<(Key, Option<Pixels>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    key: Key,
    file: Option<String>,
}

impl From<&Clip> for Thumbnail {
    fn from(clip: &Clip) -> Self {
        Self {
            key: (clip.path.clone(), (clip.modified_ms, clip.size_bytes)),
            file: clip.thumbnail.clone(),
        }
    }
}

impl From<&ClipSummary> for Thumbnail {
    fn from(clip: &ClipSummary) -> Self {
        Self {
            key: (clip.path.clone(), (clip.modified_ms, clip.size_bytes)),
            file: clip.thumbnail.clone(),
        }
    }
}

impl Thumbnail {
    pub fn of_video(path: &str, file: Option<String>) -> Self {
        Self {
            key: (path.to_owned(), (0, 0)),
            file,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    key: Key,
    file: String,
}

#[derive(Debug, Default)]
pub struct Picture {
    pub image: Image,
    pub waits: bool,
}

// Who shows pictures: they stay in memory until it leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Status,
    Gallery,
    Queue,
    Picker,
    Onboarding,
}

pub struct Pictures {
    worker: Rc<Worker>,
    kept: RefCell<Kept>,
}

impl Pictures {
    pub fn new(worker: &Rc<Worker>) -> Rc<Self> {
        Rc::new(Self {
            worker: worker.clone(),
            kept: RefCell::default(),
        })
    }

    pub fn of(&self, thumbnail: &Thumbnail) -> Picture {
        self.kept.borrow().of(thumbnail)
    }

    pub fn show(&self, holder: Holder, thumbnails: &[Thumbnail]) {
        self.kept.borrow_mut().show(holder, thumbnails.to_vec());
        self.ask();
    }

    pub fn leave(&self, holder: Holder) {
        self.kept.borrow_mut().leave(holder);
    }

    pub fn read(&self, batch: Batch) {
        self.kept.borrow_mut().read(batch);
        self.ask();
    }

    pub fn renamed(&self, old: &str, new: &str) {
        self.kept.borrow_mut().renamed(old, new);
    }

    pub fn forget_the_unreadable(&self) {
        self.kept.borrow_mut().forget_the_unreadable();
    }

    fn ask(&self) {
        let batch = self.kept.borrow_mut().next_batch();
        if !batch.is_empty() {
            self.worker.run(
                move |_| read_with(batch, picture_in),
                |read| window::with_page(|page| page.pictures_read(read)),
            );
        }
    }
}

// Only the cards that exist have their picture in memory.
#[derive(Default)]
struct Kept {
    images: HashMap<Key, Image>,
    asked: Vec<Key>,
    // The last one to draw comes first, and so do its pictures.
    shown: Vec<(Holder, Vec<Thumbnail>)>,
}

impl Kept {
    // A clip put in the folder by hand gets its thumbnail later: nothing is awaited until then.
    fn of(&self, thumbnail: &Thumbnail) -> Picture {
        let image = self.images.get(&thumbnail.key);
        Picture {
            waits: image.is_none() && thumbnail.file.is_some(),
            image: image.cloned().unwrap_or_default(),
        }
    }

    fn show(&mut self, holder: Holder, thumbnails: Vec<Thumbnail>) {
        self.shown.retain(|(other, _)| *other != holder);
        self.shown.insert(0, (holder, thumbnails));
        self.keep_the_shown();
    }

    fn leave(&mut self, holder: Holder) {
        self.shown.retain(|(other, _)| *other != holder);
        self.keep_the_shown();
    }

    fn keep_the_shown(&mut self) {
        let shown = self.shown.iter().flat_map(|(_, thumbnails)| thumbnails);
        let shown: HashSet<&Key> = shown.map(|thumbnail| &thumbnail.key).collect();
        self.images.retain(|key, _| shown.contains(key));
    }

    // One batch at a time: what left the window in the meantime is not read for nothing.
    fn next_batch(&mut self) -> Vec<Wanted> {
        if !self.asked.is_empty() {
            return Vec::new();
        }
        let mut batch: Vec<Wanted> = Vec::new();
        for thumbnail in self.shown.iter().flat_map(|(_, thumbnails)| thumbnails) {
            let Thumbnail { key, file } = thumbnail;
            let known = self.images.contains_key(key) || batch.iter().any(|one| one.key == *key);
            if let (Some(file), false) = (file, known) {
                let (key, file) = (key.clone(), file.clone());
                batch.push(Wanted { key, file });
            }
            if batch.len() == BATCH {
                break;
            }
        }
        self.asked = batch.iter().map(|wanted| wanted.key.clone()).collect();
        batch
    }

    // What could not be read, or was left without an answer, is kept empty: it is not read again at each move.
    fn read(&mut self, batch: Batch) {
        let asked = std::mem::take(&mut self.asked);
        let unanswered = asked
            .into_iter()
            .filter(|key| batch.iter().all(|(read, _)| read != key));
        for key in unanswered {
            tracing::warn!(clip = key.0, "thumbnail left without an answer");
            self.images.insert(key, Image::default());
        }
        let images = batch
            .into_iter()
            .map(|(key, pixels)| (key, pixels.map(Image::from_rgba8).unwrap_or_default()));
        self.images.extend(images);
        self.keep_the_shown();
    }

    fn renamed(&mut self, old: &str, new: &str) {
        for thumbnail in self.shown.iter_mut().flat_map(|(_, shown)| shown) {
            if thumbnail.key.0 == old {
                new.clone_into(&mut thumbnail.key.0);
            }
        }
        let known = self.images.keys().find(|(path, _)| path == old).cloned();
        if let Some(image) = known.as_ref().and_then(|key| self.images.remove(key)) {
            let stamp = known.map_or((0, 0), |(_, stamp)| stamp);
            self.images.insert((new.to_owned(), stamp), image);
        }
    }

    fn forget_the_unreadable(&mut self) {
        self.images.retain(|_, image| image.size().width > 0);
    }
}

// One picture that can not be read must not take the others of its batch with it.
fn read_with(batch: Vec<Wanted>, read: fn(&str) -> Option<Pixels>) -> Batch {
    let pictures = batch.into_iter().map(|wanted| {
        let pixels = catch_unwind(|| read(&wanted.file)).unwrap_or_else(|_| {
            tracing::error!(clip = wanted.key.0, "thumbnail reading stopped");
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
            tracing::warn!(%error, path = file, "thumbnail can not be read");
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
            key: (name.to_owned(), (modified_ms, 1)),
            file: Some(format!("{name}.jpg")),
        }
    }

    fn read(batch: Vec<Wanted>) -> Batch {
        read_with(batch, |_| Some(Pixels::new(16, 9)))
    }

    fn next(kept: &mut Kept, shown: &[Thumbnail]) -> Vec<Wanted> {
        kept.show(Holder::Gallery, shown.to_vec());
        kept.next_batch()
    }

    fn width(kept: &Kept, thumbnail: &Thumbnail) -> (u32, bool) {
        let picture = kept.of(thumbnail);
        (picture.image.size().width, picture.waits)
    }

    #[test]
    fn pictures_are_read_by_batches_and_forgotten_with_their_cards() {
        let shown: Vec<Thumbnail> = (0..10).map(|at| thumbnail(&at.to_string(), at)).collect();
        let mut kept = Kept::default();
        assert_eq!(width(&kept, &shown[0]), (0, true));
        let batch = next(&mut kept, &shown);
        assert_eq!(batch.len(), BATCH);
        assert_eq!(next(&mut kept, &shown), [], "asked twice");
        kept.read(read(batch));
        assert_eq!(next(&mut kept, &shown).len(), 2);
        kept.read(Vec::new());
        kept.show(Holder::Gallery, shown[..1].to_vec());
        assert_eq!(width(&kept, &shown[0]), (16, false));
        assert_eq!(width(&kept, &shown[1]), (0, true));
    }

    #[test]
    fn a_picture_shown_at_two_places_is_read_once_and_kept_until_both_leave() {
        let shown = [thumbnail("a", 1), thumbnail("b", 1), thumbnail("c", 1)];
        let mut kept = Kept::default();
        kept.show(Holder::Status, shown[..2].to_vec());
        kept.show(Holder::Gallery, shown[1..].to_vec());
        let batch = kept.next_batch();
        let asked: Vec<&str> = batch.iter().map(|wanted| wanted.key.0.as_str()).collect();
        assert_eq!(asked, ["b", "c", "a"], "the last one to draw comes first");
        kept.read(read(batch));
        kept.leave(Holder::Gallery);
        let widths = shown.each_ref().map(|one| width(&kept, one).0);
        assert_eq!(widths, [16, 16, 0]);
        kept.leave(Holder::Status);
        assert!(kept.images.is_empty());
    }

    #[test]
    fn a_picture_read_too_late_for_its_card_is_not_kept() {
        let mut kept = Kept::default();
        let batch = next(&mut kept, &[thumbnail("a", 1)]);
        kept.leave(Holder::Gallery);
        kept.read(read(batch));
        assert!(kept.images.is_empty());
    }

    #[test]
    fn only_a_changed_clip_has_its_picture_read_again() {
        let mut kept = Kept::default();
        let batch = next(&mut kept, &[thumbnail("a", 1)]);
        kept.read(read(batch));
        assert_eq!(next(&mut kept, &[thumbnail("a", 1)]), []);
        let mut replaced = thumbnail("a", 1);
        replaced.key.1.1 = 2;
        let batch = next(&mut kept, &[replaced]);
        assert_eq!(batch.len(), 1, "same date, other size");
        kept.read(read(batch));
        assert_eq!(next(&mut kept, &[thumbnail("a", 2)]).len(), 1);
    }

    #[test]
    fn a_picture_that_does_not_exist_yet_is_read_once_it_does() {
        let mut kept = Kept::default();
        let without = Thumbnail {
            file: None,
            ..thumbnail("a", 1)
        };
        assert_eq!(next(&mut kept, std::slice::from_ref(&without)), []);
        assert_eq!(width(&kept, &without), (0, false));
        let batch = next(&mut kept, &[thumbnail("a", 1)]);
        kept.read(read(batch));
        assert_eq!(width(&kept, &thumbnail("a", 1)), (16, false));
    }

    #[test]
    fn an_unreadable_picture_is_not_read_again() {
        let shown = [thumbnail("a", 1)];
        let mut kept = Kept::default();
        let batch = next(&mut kept, &shown);
        kept.read(read_with(batch, |_| None));
        assert_eq!(width(&kept, &shown[0]), (0, false));
        assert_eq!(next(&mut kept, &shown), []);
        kept.forget_the_unreadable();
        assert_eq!(next(&mut kept, &shown).len(), 1);
    }

    #[test]
    fn a_read_that_answers_nothing_is_not_asked_again() {
        let shown = [thumbnail("a", 1), thumbnail("b", 2)];
        let mut kept = Kept::default();
        assert_eq!(next(&mut kept, &shown[..1]).len(), 1);
        kept.read(Vec::new());
        assert_eq!(width(&kept, &shown[0]), (0, false));
        let left = next(&mut kept, &shown);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].key, shown[1].key);
    }

    #[test]
    fn a_renamed_clip_keeps_its_picture_everywhere() {
        let mut kept = Kept::default();
        let batch = next(&mut kept, &[thumbnail("old", 1)]);
        kept.read(read(batch));
        kept.show(Holder::Status, vec![thumbnail("old", 1)]);
        kept.renamed("old", "new");
        assert_eq!(kept.next_batch(), [], "the old file is not read again");
        assert_eq!(next(&mut kept, &[thumbnail("new", 1)]), []);
        assert_eq!(width(&kept, &thumbnail("new", 1)), (16, false));
        assert_eq!(width(&kept, &thumbnail("old", 1)), (0, true));
    }

    #[test]
    fn a_picture_whose_read_breaks_does_not_take_the_others_with_it() {
        let shown = ["a", "broken", "c"].map(|name| thumbnail(name, 1));
        let batch = next(&mut Kept::default(), &shown);
        let read = read_with(batch, |file| {
            assert_ne!(file, "broken.jpg", "read");
            Some(Pixels::new(1, 1))
        });
        let answered: Vec<(&str, bool)> = read
            .iter()
            .map(|(key, pixels)| (key.0.as_str(), pixels.is_some()))
            .collect();
        assert_eq!(answered, [("a", true), ("broken", false), ("c", true)]);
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

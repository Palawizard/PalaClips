use std::collections::{HashMap, HashSet};

use palaclips_engine::events::Localized;

use super::{Board, with_preview};

#[derive(Debug)]
struct Preview {
    // Tells it apart from the ones its card had before.
    number: u64,
    // None while it starts.
    id: Option<u32>,
    has_a_picture: bool,
    // Nobody looked at it any more before it had started: it stops as soon as it has.
    abandoned: bool,
    // It ended by itself: another one starts once the page is looked at again, not at once.
    over: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub key: String,
    pub number: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Moves {
    pub stop: Vec<u32>,
    pub start: Vec<Asked>,
}

#[derive(Debug, PartialEq)]
pub enum Started {
    Runs,
    Refused(Localized),
    // Stopped if it had started, and its card may wait for another one.
    Unwanted(Option<u32>),
}

#[derive(Debug)]
pub struct Previews<P> {
    live: Vec<String>,
    running: HashMap<String, Preview>,
    pictures: HashMap<String, P>,
    failed: HashSet<String>,
    asked: u64,
}

impl<P> Default for Previews<P> {
    fn default() -> Self {
        Self {
            live: Vec::new(),
            running: HashMap::new(),
            pictures: HashMap::new(),
            failed: HashSet::new(),
            asked: 0,
        }
    }
}

impl<P> Previews<P> {
    pub fn live(&self) -> &[String] {
        &self.live
    }

    pub fn picture(&self, key: &str) -> Option<&P> {
        self.pictures.get(key)
    }

    pub fn has_failed(&self, key: &str) -> bool {
        self.failed.contains(key)
    }

    pub fn running(&self) -> impl Iterator<Item = (Asked, Option<u32>)> {
        let running = self.running.iter().filter(|(_, preview)| !preview.over);
        running.map(|(key, preview)| {
            let (key, number) = (key.clone(), preview.number);
            (Asked { key, number }, preview.id)
        })
    }

    pub fn listed(&mut self, board: &Board) {
        self.live = board.live(&self.live);
    }

    pub fn ask_for(&mut self, key: &str) {
        self.live = with_preview(&self.live, key);
    }

    pub fn forget_the_pictures(&mut self) {
        self.pictures.clear();
    }

    // Previews only run for a page that is looked at.
    pub fn follow(&mut self, board: &Board, looked_at: bool) -> Moves {
        let known = |key: &&String| looked_at && board.card(key).is_some();
        let wanted: Vec<String> = self.live.iter().filter(known).cloned().collect();
        let mut stop = Vec::new();
        self.running.retain(|key, preview| {
            if wanted.contains(key) {
                return true;
            }
            preview.abandoned = true;
            stop.extend(preview.id);
            preview.id.is_none() && !preview.over
        });
        let mut start = Vec::new();
        for key in wanted {
            if !self.running.contains_key(&key) {
                self.asked += 1;
                let number = self.asked;
                self.running.insert(key.clone(), Preview::asked(number));
                start.push(Asked { key, number });
            }
        }
        Moves { stop, start }
    }

    pub fn started(&mut self, asked: &Asked, answer: Result<u32, Localized>) -> Started {
        let Some(preview) = self.preview(asked) else {
            return Started::Unwanted(answer.ok());
        };
        match answer {
            Ok(id) if preview.over => Started::Unwanted(Some(id)),
            Ok(id) if !preview.abandoned => {
                preview.id = Some(id);
                Started::Runs
            }
            Err(error) if !preview.abandoned => {
                self.running.remove(&asked.key);
                Started::Refused(error)
            }
            answer => {
                self.running.remove(&asked.key);
                Started::Unwanted(answer.ok())
            }
        }
    }

    pub fn pictured(&mut self, asked: &Asked, picture: P) -> bool {
        let shown = self.preview(asked);
        let Some(preview) = shown.filter(|preview| preview.is_followed()) else {
            return false;
        };
        preview.has_a_picture = true;
        self.failed.remove(&asked.key);
        self.pictures.insert(asked.key.clone(), picture);
        true
    }

    pub fn is_followed(&mut self, asked: &Asked) -> bool {
        let preview = self.preview(asked);
        preview.is_some_and(|preview| preview.is_followed())
    }

    pub fn waits_for_a_picture(&mut self, asked: &Asked) -> bool {
        let preview = self.preview(asked);
        preview.is_some_and(|preview| preview.id.is_some() && !preview.has_a_picture)
    }

    // The preview to stop, when it had started.
    pub fn ended(&mut self, asked: &Asked) -> Option<u32> {
        let preview = self.preview(asked)?;
        preview.over = true;
        preview.id.take()
    }

    // Whether it is worth a line: a preview is asked again each time the window comes back to the front.
    pub fn without_a_picture(&mut self, key: &str) -> bool {
        // The one of an earlier preview would pass for what the source shows now.
        self.pictures.remove(key);
        self.failed.insert(key.to_owned())
    }

    fn preview(&mut self, asked: &Asked) -> Option<&mut Preview> {
        let preview = self.running.get_mut(&asked.key);
        preview.filter(|preview| preview.number == asked.number)
    }
}

impl Preview {
    fn asked(number: u64) -> Self {
        Self {
            number,
            id: None,
            has_a_picture: false,
            abandoned: false,
            over: false,
        }
    }

    fn is_followed(&self) -> bool {
        !self.abandoned && !self.over
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::EngineConfig;

    use super::*;
    use crate::i18n::Language;
    use crate::view::capture::board;
    use crate::view::capture::tests::window;

    const KEY: &str = "window:1:app0";

    fn follow(previews: &mut Previews<u8>, looked_at: bool) -> Moves {
        let targets = [window("app0.exe", "app0", 1, false)];
        let board = board(&targets, &EngineConfig::default(), None, Language::Fr);
        previews.listed(&board);
        previews.follow(&board, looked_at)
    }

    fn started(previews: &mut Previews<u8>, id: u32) -> Asked {
        let asked = follow(previews, true).start.remove(0);
        assert_eq!(previews.started(&asked, Ok(id)), Started::Runs);
        asked
    }

    #[test]
    fn a_preview_runs_while_its_page_is_looked_at() {
        let mut previews = Previews::default();
        let asked = started(&mut previews, 7);
        assert_eq!(asked.key, KEY);
        assert_eq!(follow(&mut previews, true), Moves::default());
        assert!(previews.pictured(&asked, 1));
        let left = follow(&mut previews, false);
        assert_eq!((left.stop, left.start), (vec![7], vec![]));
        assert!(!previews.pictured(&asked, 2), "it comes after the end");
        assert_eq!(previews.picture(KEY), Some(&1));
    }

    #[test]
    fn a_preview_left_while_it_starts_is_stopped_once_it_has_started() {
        let mut previews = Previews::<u8>::default();
        let asked = follow(&mut previews, true).start.remove(0);
        assert_eq!(follow(&mut previews, false), Moves::default());
        assert_eq!(follow(&mut previews, true), Moves::default(), "one at once");
        assert_eq!(previews.started(&asked, Ok(7)), Started::Unwanted(Some(7)));
        assert_eq!(follow(&mut previews, true).start.len(), 1);
    }

    #[test]
    fn a_preview_that_ended_by_itself_starts_again_once_the_page_was_left() {
        let mut previews = Previews::default();
        let asked = started(&mut previews, 7);
        assert_eq!(previews.ended(&asked), Some(7));
        assert_eq!(previews.ended(&asked), None, "told twice");
        assert_eq!(follow(&mut previews, true), Moves::default());
        assert_eq!(follow(&mut previews, false), Moves::default());
        let again = started(&mut previews, 8);
        assert_eq!(previews.ended(&asked), None, "the end of the older one");
        assert!(!previews.pictured(&asked, 1));
        assert!(previews.pictured(&again, 2));
    }

    #[test]
    fn a_preview_that_ends_before_its_start_is_answered_is_stopped_then() {
        let mut previews = Previews::<u8>::default();
        let asked = follow(&mut previews, true).start.remove(0);
        assert_eq!(previews.ended(&asked), None);
        assert_eq!(previews.started(&asked, Ok(7)), Started::Unwanted(Some(7)));
        assert_eq!(follow(&mut previews, true), Moves::default());
    }

    #[test]
    fn a_picture_that_is_lost_is_told_once_and_leaves_the_card() {
        let mut previews = Previews::default();
        let asked = started(&mut previews, 7);
        assert!(previews.waits_for_a_picture(&asked));
        assert!(previews.pictured(&asked, 1));
        assert!(!previews.waits_for_a_picture(&asked));
        assert!(previews.without_a_picture(KEY));
        assert!(!previews.without_a_picture(KEY));
        assert!(previews.has_failed(KEY) && previews.picture(KEY).is_none());
        assert!(previews.pictured(&asked, 2));
        assert!(!previews.has_failed(KEY));
    }
}

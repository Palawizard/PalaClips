use std::time::Instant;

use crate::view::alerts::NOTICE as UNDO;

#[derive(Debug)]
struct Waiting {
    paths: Vec<String>,
    due_at: Instant,
}

// What waits here is hidden from the gallery, but still in the folder.
#[derive(Debug, Default)]
pub struct TrashQueue(Option<Waiting>);

impl TrashQueue {
    #[must_use = "the clips that waited have to go to the recycle bin"]
    pub fn put(&mut self, paths: Vec<String>, now: Instant) -> Vec<String> {
        let before = self.flush();
        if !paths.is_empty() {
            let due_at = now + UNDO;
            self.0 = Some(Waiting { paths, due_at });
        }
        before
    }

    pub fn undo(&mut self) -> Vec<String> {
        self.flush()
    }

    #[must_use = "these clips have to go to the recycle bin"]
    pub fn flush(&mut self) -> Vec<String> {
        self.0
            .take()
            .map(|waiting| waiting.paths)
            .unwrap_or_default()
    }

    pub fn due_at(&self) -> Option<Instant> {
        self.0.as_ref().map(|waiting| waiting.due_at)
    }

    pub fn hides(&self, path: &str) -> bool {
        let mut hidden = self.0.iter().flat_map(|waiting| &waiting.paths);
        hidden.any(|hidden| hidden == path)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn paths(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn clips_leave_together_once_the_time_to_undo_is_over() {
        let now = Instant::now();
        let mut trash = TrashQueue::default();
        assert!(trash.put(paths(&["a", "b"]), now).is_empty());
        assert!(trash.hides("a") && trash.hides("b") && !trash.hides("c"));
        assert_eq!(trash.due_at(), Some(now + UNDO));
        assert_eq!(trash.flush(), ["a", "b"]);
        assert!(!trash.hides("a"));
        assert!(trash.flush().is_empty());
    }

    #[test]
    fn an_undo_brings_everything_back() {
        let now = Instant::now();
        let mut trash = TrashQueue::default();
        assert!(trash.put(paths(&["a", "b"]), now).is_empty());
        assert_eq!(trash.undo(), ["a", "b"]);
        assert!(trash.due_at().is_none() && !trash.hides("a"));
    }

    #[test]
    fn a_second_trash_sends_the_first_one_away_at_once() {
        let now = Instant::now();
        let mut trash = TrashQueue::default();
        assert!(trash.put(paths(&["a"]), now).is_empty());
        let later = now + Duration::from_secs(2);
        assert_eq!(trash.put(paths(&["b"]), later), ["a"]);
        assert_eq!(trash.due_at(), Some(later + UNDO));
        assert_eq!(trash.flush(), ["b"]);
        assert_eq!(trash.due_at(), None);
    }
}

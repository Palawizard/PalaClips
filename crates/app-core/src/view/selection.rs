use std::collections::HashSet;

use palaclips_engine::library::Clip;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    None,
    Only,
    Toggle,
    Range,
}

impl Pick {
    // Shift wins over Ctrl, as in the file explorer.
    pub fn held(shift: bool, control: bool) -> Self {
        match (shift, control) {
            (true, _) => Self::Range,
            (false, true) => Self::Toggle,
            (false, false) => Self::Only,
        }
    }
}

#[derive(Debug, Default)]
pub struct Selection {
    paths: HashSet<String>,
    anchor: Option<String>,
}

impl Selection {
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn has(&self, path: &str) -> bool {
        self.paths.contains(path)
    }

    pub fn clear(&mut self) {
        self.paths.clear();
    }

    pub fn renamed(&mut self, old: &str, new: &str) {
        if self.paths.remove(old) {
            self.paths.insert(new.to_owned());
        }
        if self.anchor.as_deref() == Some(old) {
            self.anchor = Some(new.to_owned());
        }
    }

    pub fn pick(&mut self, clips: &[Clip], index: usize, pick: Pick) {
        let Some(clip) = clips.get(index) else { return };
        match pick {
            Pick::None => self.paths.clear(),
            Pick::Only => self.paths = HashSet::from([clip.path.clone()]),
            Pick::Toggle => {
                if !self.paths.remove(&clip.path) {
                    self.paths.insert(clip.path.clone());
                }
            }
            Pick::Range => {
                let start = self.anchor_in(clips).unwrap_or(index);
                let range = &clips[start.min(index)..=start.max(index)];
                self.paths = range.iter().map(|clip| clip.path.clone()).collect();
                return;
            }
        }
        self.anchor = Some(clip.path.clone());
    }

    // The keyboard may start a range on a card that was never picked.
    pub fn extend(&mut self, clips: &[Clip], from: usize, to: usize) {
        if self.anchor_in(clips).is_none() {
            self.anchor = clips.get(from).map(|clip| clip.path.clone());
        }
        self.pick(clips, to, Pick::Range);
    }

    // Keeps what is already picked. Without a start, the range comes from the first clip.
    pub fn add_range(&mut self, clips: &[Clip], to: usize) {
        if to < clips.len() {
            let start = self.anchor_in(clips).unwrap_or(0);
            let range = &clips[start.min(to)..=start.max(to)];
            self.paths
                .extend(range.iter().map(|clip| clip.path.clone()));
        }
    }

    fn anchor_in(&self, clips: &[Clip]) -> Option<usize> {
        let anchor = self.anchor.as_ref()?;
        clips.iter().position(|clip| clip.path == *anchor)
    }

    pub fn all(&mut self, clips: &[Clip]) {
        self.paths = clips.iter().map(|clip| clip.path.clone()).collect();
    }

    // A clip that is no longer listed must not be deleted by a later action.
    pub fn keep_listed(&mut self, clips: &[Clip]) {
        let listed: HashSet<&str> = clips.iter().map(|clip| clip.path.as_str()).collect();
        self.paths.retain(|path| listed.contains(path.as_str()));
    }

    // An action on a selected card is for the whole selection, in the order shown.
    pub fn targets(&self, clips: &[Clip], index: usize) -> Vec<Clip> {
        match clips.get(index) {
            Some(clip) if self.has(&clip.path) => clips
                .iter()
                .filter(|clip| self.has(&clip.path))
                .cloned()
                .collect(),
            Some(clip) => vec![clip.clone()],
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::listed_clip;

    fn clips(names: &[&str]) -> Vec<Clip> {
        names.iter().map(|name| listed_clip(name, 0)).collect()
    }

    #[test]
    fn shift_wins_over_ctrl_when_both_are_held() {
        assert_eq!(Pick::held(false, false), Pick::Only);
        assert_eq!(Pick::held(false, true), Pick::Toggle);
        assert_eq!(Pick::held(true, false), Pick::Range);
        assert_eq!(Pick::held(true, true), Pick::Range);
    }

    fn picked(selection: &Selection, clips: &[Clip]) -> String {
        let picked = clips.iter().filter(|clip| selection.has(&clip.path));
        picked.map(|clip| clip.name.as_str()).collect()
    }

    #[test]
    fn clips_are_added_one_by_one_or_from_the_last_one_picked() {
        let clips = clips(&["a", "b", "c", "d", "e"]);
        let mut selection = Selection::default();
        for (index, pick, expected) in [
            (1, Pick::Toggle, "b"),
            (3, Pick::Toggle, "bd"),
            (1, Pick::Toggle, "d"),
            (3, Pick::Range, "bcd"),
            (0, Pick::Range, "ab"),
            (2, Pick::None, ""),
            (4, Pick::Range, "cde"),
            (9, Pick::Range, "cde"),
            (0, Pick::Only, "a"),
            (1, Pick::Range, "ab"),
        ] {
            selection.pick(&clips, index, pick);
            assert_eq!(picked(&selection, &clips), expected, "{index} {pick:?}");
        }
        selection.all(&clips);
        assert_eq!(selection.len(), 5);
        selection.clear();
        assert!(selection.is_empty());
    }

    #[test]
    fn a_renamed_clip_stays_picked_and_still_starts_a_range() {
        let mut selection = Selection::default();
        selection.pick(&clips(&["a", "b", "c"]), 0, Pick::Toggle);
        let [old, new] = ["a", "x"].map(|name| listed_clip(name, 0).path);
        selection.renamed(&old, &new);
        let after = clips(&["x", "b", "c"]);
        assert_eq!(picked(&selection, &after), "x");
        selection.pick(&after, 1, Pick::Range);
        assert_eq!(picked(&selection, &after), "xb");
    }

    #[test]
    fn a_range_without_a_start_is_the_clip_itself() {
        let clips = clips(&["a", "b", "c"]);
        let mut selection = Selection::default();
        selection.pick(&clips, 2, Pick::Range);
        assert_eq!(picked(&selection, &clips), "c");
    }

    #[test]
    fn a_range_can_be_added_to_what_is_already_picked() {
        let clips = clips(&["a", "b", "c", "d", "e", "f"]);
        let mut selection = Selection::default();
        selection.add_range(&clips, 1);
        assert_eq!(picked(&selection, &clips), "ab");
        selection.pick(&clips, 3, Pick::Toggle);
        for (to, expected) in [(4, "abde"), (2, "abcde"), (9, "abcde")] {
            selection.add_range(&clips, to);
            assert_eq!(picked(&selection, &clips), expected, "{to}");
        }
    }

    #[test]
    fn an_action_is_for_the_selection_only_from_a_selected_card() {
        let clips = clips(&["a", "b", "c"]);
        let mut selection = Selection::default();
        selection.pick(&clips, 2, Pick::Toggle);
        selection.pick(&clips, 0, Pick::Toggle);
        let names = |index| -> String {
            let targets = selection.targets(&clips, index);
            targets.into_iter().map(|clip| clip.name).collect()
        };
        assert_eq!(
            (names(0), names(2), names(1)),
            ("ac".into(), "ac".into(), "b".into())
        );
        assert_eq!(names(3), "");
    }

    #[test]
    fn a_clip_that_left_the_list_is_no_longer_selected() {
        let all = clips(&["a", "b", "c"]);
        let mut selection = Selection::default();
        selection.all(&all);
        let left = clips(&["b"]);
        selection.keep_listed(&left);
        assert_eq!((selection.len(), picked(&selection, &all)), (1, "b".into()));
    }

    #[test]
    fn the_keyboard_extends_from_the_card_it_started_on() {
        let clips = clips(&["a", "b", "c", "d"]);
        let mut selection = Selection::default();
        for (from, to, expected) in [(1, 2, "bc"), (2, 3, "bcd"), (3, 0, "ab")] {
            selection.extend(&clips, from, to);
            assert_eq!(picked(&selection, &clips), expected);
        }
        selection.pick(&clips, 3, Pick::None);
        selection.extend(&clips, 3, 2);
        assert_eq!(picked(&selection, &clips), "cd");
    }
}

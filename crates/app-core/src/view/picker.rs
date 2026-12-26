use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;

use crate::clips::Listing;
use crate::i18n::{Language, phrase};
use crate::view::filters::Filters;
use crate::view::format::bytes;
use crate::view::gallery::{Calendar, game_beside_the_title};
use crate::view::grid::{CardLayout, CardSize, Grid, PlacedCard, Viewport};
use crate::view::selection::{Pick, Selection};
use crate::view::steps::Step;

const CARD: CardSize = CardSize {
    least: 200.0,
    body: 58.0,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Step(Step),
    First,
    Last,
}

// The clips to choose in the box of the compression page.
#[derive(Debug, Default)]
pub struct Picker {
    pub filters: Filters,
    pub games: Vec<String>,
    pub error: Option<Localized>,
    pub view: Viewport,
    clips: Option<Vec<Clip>>,
    selection: Selection,
    focus: usize,
    // The clip under the focus, once it had it.
    focused: Option<String>,
    grid: Option<Grid>,
    width: f32,
    request: u64,
}

impl Picker {
    // The filters stay from one time to the next.
    pub fn open(&mut self) -> u64 {
        *self = Self {
            filters: std::mem::take(&mut self.filters),
            games: std::mem::take(&mut self.games),
            request: self.request,
            ..Self::default()
        };
        self.ask()
    }

    pub fn ask(&mut self) -> u64 {
        self.request += 1;
        self.request
    }

    pub fn change_filters(&mut self, change: impl FnOnce(&mut Filters)) -> u64 {
        change(&mut self.filters);
        self.focus = 0;
        self.focused = None;
        self.view.top = 0.0;
        self.ask()
    }

    // Whether the clip under the focus has another place.
    pub fn loaded(&mut self, request: u64, answer: Result<Listing, Localized>) -> bool {
        if request != self.request {
            return false;
        }
        match answer {
            Ok(listing) => {
                self.games = listing.games;
                self.clips = Some(listing.clips);
                self.error = None;
                self.arrange();
                self.follow_focus()
            }
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    // The clip that had the focus may have moved in the list, or left it.
    fn follow_focus(&mut self) -> bool {
        let clips = self.listed();
        let path = self.focused.as_ref();
        let found = path.and_then(|path| clips.iter().position(|clip| clip.path == *path));
        let index = found.unwrap_or_else(|| self.focus.min(clips.len().saturating_sub(1)));
        let moved = index != self.focus;
        if self.focused.is_none() {
            self.focus = index;
            return false;
        }
        self.took_focus(index);
        moved
    }

    pub fn show_focus(&mut self) {
        if let Some(grid) = &self.grid {
            self.view.top = grid.top_showing(self.focus, self.view);
        }
    }

    pub fn look(&mut self, width: f32, view: Viewport) {
        self.view = view;
        if self.width != width {
            self.width = width;
            self.arrange();
        }
    }

    fn arrange(&mut self) {
        let count = self.listed().len();
        self.grid = (self.width > 0.0).then(|| Grid::without_days(count, CARD, self.width));
    }

    pub fn listed(&self) -> &[Clip] {
        self.clips.as_deref().unwrap_or_default()
    }

    pub fn finds_nothing(&self) -> bool {
        self.error.is_none() && self.clips.as_ref().is_some_and(Vec::is_empty)
    }

    pub fn is_picked(&self, clip: &Clip) -> bool {
        self.selection.has(&clip.path)
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn took_focus(&mut self, index: usize) {
        self.focus = index;
        self.focused = self.listed().get(index).map(|clip| clip.path.clone());
    }

    pub fn toggle(&mut self, index: usize, whole_range: bool) {
        let clips = self.clips.as_deref().unwrap_or_default();
        if whole_range {
            self.selection.add_range(clips, index);
        } else {
            self.selection.pick(clips, index, Pick::Toggle);
        }
        self.took_focus(index);
    }

    pub fn pick_all(&mut self) {
        let clips = self.clips.as_deref().unwrap_or_default();
        self.selection.all(clips);
    }

    pub fn go(&mut self, to: Move) {
        let Some(grid) = &self.grid else { return };
        let index = match to {
            Move::Step(step) => grid.neighbour(self.focus, step),
            Move::First => 0,
            Move::Last => self.listed().len().saturating_sub(1),
        };
        self.took_focus(index);
        self.show_focus();
    }

    // A clip picked under other filters is not added without being seen.
    pub fn picked(&self) -> impl Iterator<Item = &Clip> {
        self.listed().iter().filter(|clip| self.is_picked(clip))
    }

    pub fn layout(&self) -> Option<CardLayout> {
        self.grid.as_ref().map(Grid::layout)
    }

    pub fn height(&self) -> f32 {
        self.grid.as_ref().map_or(0.0, Grid::height)
    }

    pub fn placed(&self) -> Vec<PlacedCard> {
        let grid = self.grid.as_ref();
        grid.map_or_else(Vec::new, |grid| grid.cards_with(self.focus, self.view))
    }

    pub fn tab_stop(&self, cards: &[PlacedCard]) -> usize {
        let grid = self.grid.as_ref();
        grid.map_or(self.focus, |grid| {
            grid.tab_stop(cards, self.focus, self.view)
        })
    }

    pub fn add_label(&self, language: Language) -> String {
        let count = self.picked().count();
        phrase(language, "picker.add", &[("count", count.into())])
    }

    pub fn summary(&self, language: Language) -> String {
        let (count, size) = self
            .picked()
            .fold((0, 0), |(count, size): (u64, u64), clip| {
                (count + 1, size + clip.size_bytes)
            });
        if count == 0 {
            return String::new();
        }
        let size = bytes(language, size, 0);
        let params = [("count", count.into()), ("size", size.into())];
        phrase(language, "picker.summary", &params)
    }
}

// An automatic name already says the game.
pub fn card_detail(calendar: &Calendar, clip: &Clip) -> String {
    let language = calendar.language;
    let game = game_beside_the_title(clip);
    let about = if game.is_empty() {
        calendar.day_and_time(clip.modified_ms)
    } else {
        game.to_owned()
    };
    format!("{about} · {}", bytes(language, clip.size_bytes, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::listed_clip;
    use crate::view::time::Zone;

    const WIDE: f32 = 676.0;

    fn listing(names: &str) -> Listing {
        let clips = names.chars();
        Listing {
            clips: clips
                .map(|name| listed_clip(&name.to_string(), 0))
                .collect(),
            games: vec!["Fortnite".into()],
        }
    }

    fn shown(names: &str) -> Picker {
        let mut picker = Picker::default();
        let request = picker.open();
        picker.look(
            WIDE,
            Viewport {
                top: 0.0,
                height: 300.0,
            },
        );
        picker.loaded(request, Ok(listing(names)));
        picker
    }

    fn picked(picker: &Picker) -> String {
        picker.picked().map(|clip| clip.name.as_str()).collect()
    }

    #[test]
    fn clips_are_picked_one_by_one_or_by_range_in_the_order_of_the_list() {
        let mut picker = shown("abcdef");
        for (index, whole_range, expected) in [
            (4, false, "e"),
            (1, false, "be"),
            (3, true, "bcde"),
            (1, false, "cde"),
            (9, false, "cde"),
        ] {
            picker.toggle(index, whole_range);
            assert_eq!(picked(&picker), expected, "{index}");
        }
        picker.pick_all();
        assert_eq!(picked(&picker), "abcdef");
    }

    #[test]
    fn a_clip_hidden_by_a_filter_stays_picked_but_is_not_added() {
        let mut picker = shown("abc");
        picker.toggle(0, false);
        picker.toggle(2, false);
        let request = picker.change_filters(|filters| filters.favorites = true);
        picker.loaded(request, Ok(listing("cd")));
        assert_eq!(picked(&picker), "c");
        let request = picker.change_filters(|filters| filters.favorites = false);
        picker.loaded(request, Ok(listing("abc")));
        assert_eq!(picked(&picker), "ac");
    }

    #[test]
    fn opening_again_forgets_the_clips_but_not_the_filters() {
        let mut picker = shown("abc");
        picker.toggle(2, false);
        let late = picker.change_filters(|filters| filters.search = "c".into());
        let request = picker.open();
        picker.loaded(late, Ok(listing("c")));
        assert!(picker.listed().is_empty() && !picker.finds_nothing());
        picker.loaded(request, Ok(listing("abc")));
        assert_eq!((picked(&picker).as_str(), picker.focus()), ("", 0));
        assert_eq!(picker.filters.search, "c");
    }

    #[test]
    fn the_keyboard_reaches_every_card_and_brings_it_into_view() {
        let mut picker = shown("abcdefghijk");
        for (to, expected) in [
            (Move::Step(Step::Right), 1),
            (Move::Step(Step::Down), 4),
            (Move::Last, 10),
            (Move::Step(Step::Right), 10),
            (Move::Step(Step::Up), 7),
            (Move::First, 0),
        ] {
            picker.go(to);
            assert_eq!(picker.focus(), expected, "{to:?}");
            let layout = picker.layout().expect("layout");
            let cards = picker.placed();
            let card = cards.iter().find(|card| card.index == expected);
            let card = card.expect("card with the focus");
            let view = picker.view;
            assert!(card.y >= view.top && card.y + layout.height <= view.top + view.height);
            assert_eq!(picker.tab_stop(&cards), expected);
        }
    }

    #[test]
    fn a_shorter_list_keeps_the_focus_on_a_card() {
        let mut picker = shown("abcdef");
        picker.go(Move::Last);
        let request = picker.ask();
        picker.loaded(request, Ok(listing("ab")));
        assert_eq!(picker.focus(), 1);
        let request = picker.ask();
        picker.loaded(request, Ok(listing("")));
        assert!(picker.finds_nothing() && picker.placed().is_empty());
        let request = picker.ask();
        picker.loaded(request, Err(Localized::new("internal_error")));
        assert!(!picker.finds_nothing() && picker.error.is_some());
    }

    #[test]
    fn the_focus_follows_its_clip_when_others_arrive_or_leave() {
        let mut picker = shown("abcdefghijk");
        picker.took_focus(1);
        let mut focus_in = |names: &str| {
            let request = picker.ask();
            picker.loaded(request, Ok(listing(names)));
            let clip = picker.listed().get(picker.focus());
            clip.map(|clip| clip.name.clone()).unwrap_or_default()
        };
        assert_eq!(focus_in("xabcdefghijk"), "b");
        assert_eq!(focus_in("bcdefghijk"), "b");
        assert_eq!(focus_in("cdefghijk"), "c", "the clip at its place");
        assert_eq!(focus_in("abcdefghijk"), "c", "followed in turn");
    }

    #[test]
    fn the_total_of_the_picked_clips_is_said() {
        let mut picker = shown("ab");
        assert_eq!(picker.summary(Language::Fr), "");
        for clip in picker.clips.iter_mut().flatten() {
            clip.size_bytes = 30 * 1024 * 1024;
        }
        picker.toggle(0, false);
        assert_eq!(picker.summary(Language::En), "1 clip · 30 MB");
        picker.toggle(1, false);
        assert_eq!(picker.summary(Language::En), "2 clips · 60 MB");
        assert_eq!(picker.add_label(Language::En), "Add (2)");
    }

    #[test]
    fn a_card_says_the_day_or_the_game_whichever_its_title_does_not() {
        let calendar = Calendar {
            language: Language::En,
            zone: Zone::named("UTC"),
            now_ms: 1_774_778_400_000,
        };
        let mut clip = listed_clip("ace", calendar.now_ms);
        clip.game = "Fortnite".into();
        clip.size_bytes = 30 * 1024 * 1024;
        assert_eq!(card_detail(&calendar, &clip), "Fortnite · 30 MB");
        clip.name = "Fortnite_2026-03-29_10-00-00".into();
        assert_eq!(card_detail(&calendar, &clip), "Today 10:00 AM · 30 MB");
    }
}

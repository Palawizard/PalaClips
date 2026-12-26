use std::collections::HashSet;
use std::time::Instant;

use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;

use crate::clips::Listing;
use crate::view::filters::Filters;
use crate::view::gallery::{Calendar, Notice, TrashNotice, error_shown};
use crate::view::grid::{Grid, PlacedCard, Viewport};
use crate::view::library::PendingRefresh;
use crate::view::menu::CardAction;
use crate::view::selection::{Pick, Selection};
use crate::view::steps::Step;
use crate::view::trash::TrashQueue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Alone,
    Extend,
    KeepSelection,
}

#[derive(Debug)]
pub struct OpenMenu {
    pub targets: Vec<Clip>,
    pub actions: Vec<CardAction>,
}

#[derive(Debug)]
pub struct Renaming {
    pub path: String,
    pub sent: bool,
    // Someone who clicked elsewhere does not want to come back to the card.
    pub left: bool,
    pub error: Option<Localized>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum AfterLoad {
    #[default]
    KeepFocus,
    FocusHere,
    FocusOn(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTo {
    Card,
    Search,
}

#[derive(Debug, Default)]
pub struct Focus {
    pub index: usize,
    pub path: Option<String>,
    pub held: bool,
}

// What the page has to say, one thing at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Message<'a> {
    Trash(&'a TrashNotice),
    Error(&'a Localized),
    Notice(&'a Notice),
}

#[derive(Debug, Default)]
pub struct State {
    pub filters: Filters,
    pub clips: Option<Vec<Clip>>,
    pub games: Vec<String>,
    pub error: Option<Localized>,
    pub list_error: Option<Localized>,
    pub notice: Option<Notice>,
    pub trash: TrashQueue,
    pub trash_notice: Option<TrashNotice>,
    pub selection: Selection,
    pub focus: Focus,
    pub grid: Option<Grid>,
    pub width: f32,
    pub view: Viewport,
    pub menu: Option<OpenMenu>,
    pub renaming: Option<Renaming>,
    pub library: PendingRefresh,
    leaving: HashSet<String>,
    request: u64,
    after_load: AfterLoad,
    stale: bool,
}

impl State {
    pub fn listed(&self) -> &[Clip] {
        self.clips.as_deref().unwrap_or_default()
    }

    // Only the notice about the recycle bin has an end to catch: the others wait for it.
    pub fn message(&self) -> Option<Message<'_>> {
        let error = error_shown(self.error.as_ref(), self.list_error.as_ref());
        let trash = self.trash_notice.as_ref().map(Message::Trash);
        trash
            .or(error.map(Message::Error))
            .or(self.notice.as_ref().map(Message::Notice))
    }

    // An error behind the notice about the recycle bin: nobody has read it.
    pub fn unread_error(&mut self) -> Option<Localized> {
        self.trash_notice.as_ref()?;
        self.error.take()
    }

    // What is on screen has been read, and the next action takes its place.
    pub fn forget_messages(&mut self) {
        self.notice = None;
        if self.trash_notice.is_none() {
            self.error = None;
        }
    }

    pub fn ask(&mut self) -> u64 {
        self.request += 1;
        self.stale = false;
        self.request
    }

    // The clips do not move under an open menu or a name being typed.
    fn is_busy(&self) -> bool {
        self.menu.is_some() || self.renaming.is_some()
    }

    pub fn is_late(&self) -> bool {
        self.stale && !self.is_busy()
    }

    pub fn loaded(
        &mut self,
        request: u64,
        answer: Result<Listing, Localized>,
        calendar: &Calendar,
    ) -> Option<FocusTo> {
        if request != self.request {
            return None;
        }
        if self.is_busy() {
            self.stale = true;
            return None;
        }
        let after = std::mem::take(&mut self.after_load);
        let listing = match answer {
            Ok(listing) => listing,
            Err(error) => {
                self.list_error = Some(error);
                return (after != AfterLoad::KeepFocus).then(|| self.focus_here());
            }
        };
        self.list_error = None;
        let mut clips = listing.clips;
        clips.retain(|clip| !self.throws_away(&clip.path));
        self.selection.keep_listed(&clips);
        self.games = listing.games;
        self.clips = Some(clips);
        self.arrange(calendar);
        if let AfterLoad::FocusOn(path) = &after {
            self.focus.path = Some(path.clone());
        }
        let lost = !self.follow_focus();
        (after != AfterLoad::KeepFocus || (lost && self.focus.held)).then(|| self.focus_here())
    }

    pub fn arrange(&mut self, calendar: &Calendar) {
        self.grid = (self.width > 0.0)
            .then(|| Grid::new(self.listed(), self.filters.sort, calendar, self.width));
    }

    // False when the clip that had the focus is gone: the one at its place takes over.
    fn follow_focus(&mut self) -> bool {
        let clips = self.clips.as_deref().unwrap_or_default();
        let focus = &mut self.focus;
        let kept = focus.path.as_ref();
        let found = kept.and_then(|path| clips.iter().position(|clip| clip.path == *path));
        focus.index = found.unwrap_or_else(|| focus.index.min(clips.len().saturating_sub(1)));
        focus.path = clips.get(focus.index).map(|clip| clip.path.clone());
        found.is_some()
    }

    fn focus_on(&mut self, index: usize) -> FocusTo {
        self.took_focus(index);
        self.focus_here()
    }

    pub fn took_focus(&mut self, index: usize) {
        let path = self.listed().get(index).map(|clip| clip.path.clone());
        self.focus = Focus {
            index,
            held: path.is_some(),
            path,
        };
    }

    pub fn focus_here(&mut self) -> FocusTo {
        self.focus.held = !self.listed().is_empty();
        if !self.focus.held {
            return FocusTo::Search;
        }
        if let Some(grid) = &self.grid {
            self.view.top = grid.top_showing(self.focus.index, self.view);
        }
        FocusTo::Card
    }

    pub fn change_filters(&mut self, change: impl FnOnce(&mut Filters)) {
        change(&mut self.filters);
        self.selection.clear();
        self.focus = Focus::default();
        self.view.top = 0.0;
    }

    pub fn focus_on_after_load(&mut self, path: String) {
        self.after_load = AfterLoad::FocusOn(path);
    }

    pub fn focus_after_load(&mut self) {
        self.after_load = AfterLoad::FocusHere;
    }

    pub fn go(&mut self, step: Step, how: Move) -> Option<FocusTo> {
        let from = self.focus.index;
        let to = self.grid.as_ref()?.neighbour(from, step);
        let clips = self.clips.as_deref()?;
        match how {
            Move::Alone => self.selection.pick(clips, to, Pick::None),
            Move::Extend => self.selection.extend(clips, from, to),
            Move::KeepSelection => {}
        }
        Some(self.focus_on(to))
    }

    pub fn pick(&mut self, index: usize, pick: Pick) {
        let clips = self.clips.as_deref().unwrap_or_default();
        self.selection.pick(clips, index, pick);
    }

    pub fn select_all(&mut self) {
        let clips = self.clips.as_deref().unwrap_or_default();
        self.selection.all(clips);
    }

    pub fn selected(&self) -> Vec<Clip> {
        let mut clips = self.listed().iter();
        let first = clips.position(|clip| self.selection.has(&clip.path));
        first.map_or_else(Vec::new, |index| {
            self.selection.targets(self.listed(), index)
        })
    }

    #[must_use = "the clips that waited have to go to the recycle bin"]
    pub fn hide(&mut self, targets: &[Clip], calendar: &Calendar, now: Instant) -> Vec<String> {
        let paths: Vec<String> = targets.iter().map(|clip| clip.path.clone()).collect();
        let first = self
            .listed()
            .iter()
            .position(|clip| paths.contains(&clip.path));
        let Some(notice) = TrashNotice::of(targets) else {
            return Vec::new();
        };
        self.trash_notice = Some(notice);
        if let Some(clips) = &mut self.clips {
            clips.retain(|clip| !paths.contains(&clip.path));
        }
        self.selection.clear();
        self.focus.path = None;
        self.focus.index = first.unwrap_or(self.focus.index);
        self.follow_focus();
        self.arrange(calendar);
        self.trash.put(paths, now)
    }

    pub fn undo_trash(&mut self) {
        self.trash_notice = None;
        if let Some(path) = self.trash.undo().into_iter().next() {
            self.after_load = AfterLoad::FocusOn(path);
        }
    }

    pub fn throws_away(&self, path: &str) -> bool {
        self.trash.hides(path) || self.leaving.contains(path)
    }

    // Until the file is really gone, a list read before must not show it again.
    pub fn throwing(&mut self, paths: &[String]) {
        self.leaving.extend(paths.iter().cloned());
    }

    pub fn thrown(&mut self, paths: &[String]) {
        for path in paths {
            self.leaving.remove(path);
        }
    }

    pub fn starred(&mut self, paths: &[String], favorite: bool) {
        for clip in self.clips.iter_mut().flatten() {
            if paths.contains(&clip.path) {
                clip.favorite = favorite;
            }
        }
    }

    pub fn renamed(&mut self, old: &str, renamed: Clip) {
        let clips = self.clips.iter_mut().flatten();
        let Some(clip) = clips.into_iter().find(|clip| clip.path == old) else {
            return;
        };
        let new = &renamed.path;
        self.selection.renamed(old, new);
        if self.focus.path.as_deref() == Some(old) {
            self.focus.path = Some(new.clone());
        }
        clip.name = renamed.name;
        clip.path = renamed.path;
    }

    pub fn placed(&self) -> Vec<PlacedCard> {
        let grid = self.grid.as_ref();
        grid.map_or_else(Vec::new, |grid| {
            grid.cards_with(self.focus.index, self.view)
        })
    }

    pub fn tab_stop(&self, cards: &[PlacedCard]) -> usize {
        let focus = self.focus.index;
        let grid = self.grid.as_ref();
        grid.map_or(focus, |grid| grid.tab_stop(cards, focus, self.view))
    }

    pub fn hidden(&mut self) {
        self.library.cancel();
        self.selection.clear();
        self.focus.held = false;
        self.after_load = AfterLoad::KeepFocus;
        (self.menu, self.renaming) = (None, None);
        (self.notice, self.error, self.list_error) = (None, None, None);
    }
}

#[cfg(test)]
mod tests;

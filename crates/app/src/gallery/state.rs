use std::collections::HashSet;
use std::time::Instant;

use palaclips_app_core::view::filters::Filters;
use palaclips_app_core::view::gallery::{Calendar, Step};
use palaclips_app_core::view::grid::{Grid, PlacedCard, Viewport};
use palaclips_app_core::view::library::PendingRefresh;
use palaclips_app_core::view::menu::CardAction;
use palaclips_app_core::view::selection::{Pick, Selection};
use palaclips_app_core::view::trash::TrashQueue;
use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;

use super::keys::Move;
use super::pictures::Pictures;

pub struct Listing {
    pub clips: Vec<Clip>,
    pub games: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Copied(usize),
    Gone(Box<Clip>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TrashNotice {
    One(Box<Clip>),
    Many(usize),
}

pub struct OpenMenu {
    pub targets: Vec<Clip>,
    pub actions: Vec<CardAction>,
}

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

// Where the page has to put the focus itself, because what had it is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTo {
    Card,
    Search,
}

#[derive(Default)]
pub struct Focus {
    pub index: usize,
    pub path: Option<String>,
    pub held: bool,
}

#[derive(Default)]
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
    pub pictures: Pictures,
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

    pub fn ask(&mut self) -> u64 {
        self.request += 1;
        self.stale = false;
        self.request
    }

    // The clips do not move under an open menu or a name being typed.
    fn is_busy(&self) -> bool {
        self.menu.is_some() || self.renaming.is_some()
    }

    // True once the clips that arrived too early have to be read.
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
        clips.retain(|clip| !self.trash.hides(&clip.path) && !self.leaving.contains(&clip.path));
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

    pub fn change_filters(&mut self, change: impl FnOnce(&mut Filters, &[String])) {
        change(&mut self.filters, &self.games);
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
            Move::Alone => self.selection.pick(clips, to, Pick::Alone),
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
        self.trash_notice = match targets {
            [] => return Vec::new(),
            [clip] => Some(TrashNotice::One(Box::new(clip.clone()))),
            _ => Some(TrashNotice::Many(targets.len())),
        };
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

    pub fn renamed(&mut self, old: &str, new: String) {
        let clips = self.clips.iter_mut().flatten();
        let Some(clip) = clips.into_iter().find(|clip| clip.path == old) else {
            return;
        };
        let name = std::path::Path::new(&new).file_stem();
        clip.name = name.unwrap_or_default().to_string_lossy().into_owned();
        self.pictures.renamed(old, &new, clip.modified_ms);
        self.selection.renamed(old, &new);
        if self.focus.path.as_deref() == Some(old) {
            self.focus.path = Some(new.clone());
        }
        clip.path = new;
    }

    // The card with the focus always exists, even out of view: the keyboard would be lost with it.
    pub fn placed(&self) -> Vec<PlacedCard> {
        let Some(grid) = &self.grid else {
            return Vec::new();
        };
        let mut cards = grid.cards_in(self.view);
        if !cards.iter().any(|card| card.index == self.focus.index) {
            cards.extend(grid.card(self.focus.index));
            cards.sort_by_key(|card| card.index);
        }
        cards
    }

    pub fn tab_stop(&self, cards: &[PlacedCard]) -> usize {
        let height = self.grid.as_ref().map_or(0.0, |grid| grid.layout().height);
        let (top, bottom) = (self.view.top, self.view.top + self.view.height);
        let mut visible = cards
            .iter()
            .filter(|card| card.y + height > top && card.y < bottom);
        let first = visible.clone().next().map(|card| card.index);
        if visible.any(|card| card.index == self.focus.index) {
            return self.focus.index;
        }
        first.unwrap_or(self.focus.index)
    }

    pub fn hidden(&mut self) {
        self.library.cancel();
        self.pictures.forget();
        self.selection.clear();
        self.focus.held = false;
        self.after_load = AfterLoad::KeepFocus;
        (self.menu, self.renaming) = (None, None);
        (self.notice, self.error, self.list_error) = (None, None, None);
    }
}

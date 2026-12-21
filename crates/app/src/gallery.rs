use std::cell::{Cell, RefCell};
use std::panic::catch_unwind;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::clips::Listing;
use palaclips_app_core::i18n::Language;
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::filters::{Filters, KINDS, PERIODS, SORTS};
use palaclips_app_core::view::gallery::{Calendar, Listed, counted, error_shown, listed};
use palaclips_app_core::view::grid::{DAY_HEIGHT, GAP, INSET, Viewport};
use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;
use slint::{ComponentHandle, Global, SharedString, Timer, TimerMode};

use crate::rows::Rows;
use crate::tiles::thumbnail;
use crate::ui::{Gallery, GalleryCard, GalleryDay, GalleryState, MainWindow, MenuRow};
use crate::window;
use crate::worker::{Outcome, Unanswered, Worker, noted};

mod actions;
mod cards;
mod keys;
mod pictures;
mod scene;
mod state;

use pictures::Wanted;
use scene::Scene;
pub use state::Notice;
use state::{FocusTo, State};

const SEARCH_PAUSE: Duration = Duration::from_millis(150);

#[derive(Default)]
struct Models {
    cards: Rows<GalleryCard>,
    days: Rows<GalleryDay>,
    sorts: Rows<MenuRow>,
    kinds: Rows<MenuRow>,
    periods: Rows<MenuRow>,
    games: Rows<MenuRow>,
    shortcuts: Rows<MenuRow>,
    menu: Rows<MenuRow>,
}

#[derive(Default)]
struct Timers {
    library: Timer,
    search: Timer,
    notice: Timer,
    trash: Timer,
}

pub struct GalleryPage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    shown: Cell<bool>,
    state: RefCell<State>,
    models: Models,
    timers: Timers,
}

impl GalleryPage {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>, worker: &Rc<Worker>) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            shown: Cell::new(false),
            state: RefCell::default(),
            models: Models::default(),
            timers: Timers::default(),
        });
        page.connect_models();
        page.connect_filters();
        page.connect_cards();
        page
    }

    pub fn show(&self) {
        self.shown.set(true);
        self.refresh();
        self.load();
    }

    pub fn show_on(&self, path: String) {
        self.state.borrow_mut().focus_on_after_load(path);
        self.show();
    }

    pub fn hide(&self) {
        if self.shown.replace(false) {
            self.timers.notice.stop();
            self.throw_waiting();
            self.state.borrow_mut().hidden();
            self.models
                .cards
                .update(Vec::new(), |_| (), scene::same_card);
        }
    }

    // The app may stop right after the window, before the worker had time to do it.
    pub fn close(&self) {
        let waiting = self.state.borrow_mut().trash.flush();
        let answer = self.core.trash_clips(waiting.clone());
        crate::worker::tell_lost(&self.core, &waiting, &answer);
    }

    pub fn refresh(&self) {
        if !self.shown.get() {
            return;
        }
        let calendar = self.calendar();
        let (models, language) = (&self.models, calendar.language);
        models.sorts.replace(scene::sort_choices(language));
        models.kinds.replace(scene::kind_choices(language));
        models.periods.replace(scene::period_choices(language));
        models.shortcuts.replace(scene::shortcut_rows(language));
        self.state.borrow_mut().arrange(&calendar);
        self.draw();
    }

    fn calendar(&self) -> Calendar {
        Calendar::now(self.core.language())
    }

    pub fn library_changed(self: &Rc<Self>, change: LibraryChange) {
        if !self.shown.get() {
            return;
        }
        let wait = self.state.borrow_mut().library.push(change, Instant::now());
        self.after(&self.timers.library, wait, |page| {
            let changed = page.state.borrow_mut().library.take(Instant::now());
            if changed.is_some() {
                page.load();
            }
        });
    }

    fn after(self: &Rc<Self>, timer: &Timer, pause: Duration, action: fn(&Rc<Self>)) {
        let page = Rc::downgrade(self);
        timer.start(TimerMode::SingleShot, pause, move || with(&page, action));
    }

    fn ask<T: Unanswered + Send + 'static>(
        &self,
        work: impl FnOnce(&AppCore) -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + Send + 'static,
    ) {
        self.worker.run(work, |answer| {
            window::with_page(|page| done(page.gallery(), answer));
        });
    }

    fn change<T: Outcome + Send + 'static>(
        &self,
        clips: Vec<String>,
        work: impl FnOnce(&AppCore) -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + Send + 'static,
    ) {
        self.worker
            .act(clips, work, |page, answer| done(page.gallery(), answer));
    }

    fn load(&self) {
        let mut state = self.state.borrow_mut();
        let request = state.ask();
        let query = state.filters.query(&self.calendar());
        drop(state);
        self.ask(
            move |core| noted(core.clip_listing(&query), "galerie"),
            move |page, answer| page.loaded(request, answer),
        );
    }

    fn load_if_late(&self) {
        if self.state.borrow().is_late() {
            self.load();
        }
    }

    fn loaded(&self, request: u64, answer: Result<Listing, Localized>) {
        if !self.shown.get() {
            return;
        }
        let calendar = self.calendar();
        let focus = self.state.borrow_mut().loaded(request, answer, &calendar);
        self.draw();
        self.give_focus(focus);
    }

    // The player or another page may have taken the place of the gallery since.
    fn fail(&self, error: Localized) {
        if self.shown.get() {
            self.tell(error);
        } else {
            window::with_page(|page| page.fail(error));
        }
    }

    pub fn tell(&self, error: Localized) {
        self.state.borrow_mut().error = Some(error);
        self.draw();
    }

    fn give_focus(&self, focus: Option<FocusTo>) {
        let shown = Gallery::get(&self.ui);
        match focus {
            None => {}
            Some(FocusTo::Search) => {
                shown.set_search_requests(shown.get_search_requests().wrapping_add(1));
            }
            Some(FocusTo::Card) => {
                let top = self.state.borrow().view.top;
                shown.set_content_y(-top);
                shown.set_wants_focus(true);
                shown.set_focus_requests(shown.get_focus_requests().wrapping_add(1));
            }
        }
    }

    fn draw(&self) {
        if !self.shown.get() {
            return;
        }
        let calendar = self.calendar();
        let language = calendar.language;
        {
            let shown = Gallery::get(&self.ui);
            let state = self.state.borrow();
            let clips = state.clips.as_ref();
            let count = clips.map(|clips| counted(language, "gallery.count", clips.len()));
            let selected = state.selection.len();
            shown.set_state(state_of(&state));
            shown.set_total(state.listed().len() as i32);
            shown.set_count(count.unwrap_or_default().into());
            shown.set_selected(selected as i32);
            shown.set_selected_text(counted(language, "gallery.selected", selected).into());
            show_messages(&shown, &state, language);
            self.show_filters(&shown, &state, language);
        }
        self.draw_cards(&calendar);
    }

    fn show_filters(&self, shown: &Gallery<'_>, state: &State, language: Language) {
        let filters = &state.filters;
        shown.set_sort(place(&SORTS, &filters.sort));
        shown.set_kind(place(&KINDS, &filters.kind));
        shown.set_period(place(&PERIODS, &filters.period));
        shown.set_favorites(filters.favorites);
        let games = scene::game_choices(language, &state.games);
        self.models.games.replace(games);
        let game = filters.game.as_ref();
        shown.set_game(game.map_or(0, |game| place(&state.games, game) + 1));
    }

    fn draw_cards(&self, calendar: &Calendar) {
        let config = self.core.config();
        let shown = Gallery::get(&self.ui);
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let scene = Scene {
            calendar,
            audio: &config.audio,
            sort: state.filters.sort,
        };
        let placed = state.placed();
        let clips = state.clips.as_deref().unwrap_or_default();
        let clip_at = |index: usize| clips.get(index);
        let near: Vec<&Clip> = placed
            .iter()
            .filter_map(|card| clip_at(card.index))
            .collect();
        state.pictures.keep_only(&near);
        let cards = placed.iter().zip(&near).map(|(place, clip)| {
            let selected = state.selection.has(&clip.path);
            scene.card(clip, place, state.pictures.get(clip), selected)
        });
        let cards: Vec<GalleryCard> = cards.collect();
        let days = state.grid.iter().flat_map(|grid| grid.days_in(state.view));
        let days: Vec<GalleryDay> = days.map(|day| scene.day(day)).collect();
        if let Some(grid) = &state.grid {
            shown.set_grid_height(grid.height());
            shown.set_card_width(grid.layout().width);
            shown.set_card_height(grid.layout().height);
            shown.set_columns(grid.layout().columns as i32);
            shown.set_inset(INSET);
            shown.set_gap(GAP);
            shown.set_day_height(DAY_HEIGHT);
        }
        shown.set_tab_stop(state.tab_stop(&placed) as i32);
        shown.set_focused(state.focus.index as i32);
        // The card of a clip just removed still exists when the focus is asked for, at the same place.
        let focused = clip_at(state.focus.index).map(|clip| clip.path.as_str());
        shown.set_focused_path(focused.unwrap_or_default().into());
        // A card made again at another place takes back the focus it had.
        shown.set_wants_focus(state.focus.held);
        self.models.days.replace(days);
        self.models
            .cards
            .update(cards, |card| card.path.clone(), scene::same_card);
        let batch = state.pictures.next_batch(&near);
        if !batch.is_empty() {
            self.ask(
                move |_| read_pictures(batch, thumbnail),
                Self::pictures_read,
            );
        }
    }

    fn pictures_read(self: &Rc<Self>, read: pictures::Batch) {
        self.state.borrow_mut().pictures.read(read);
        if self.shown.get() {
            self.draw_cards(&self.calendar());
        }
    }

    fn look(&self, width: f32, view: Viewport) {
        let mut state = self.state.borrow_mut();
        if state.width == width && state.view == view {
            return;
        }
        let calendar = self.calendar();
        state.view = view;
        if state.width != width {
            state.width = width;
            state.arrange(&calendar);
        }
        drop(state);
        if self.shown.get() {
            self.draw_cards(&calendar);
        }
    }

    fn change_filters(&self, change: impl FnOnce(&mut Filters, &[String])) {
        self.state.borrow_mut().change_filters(change);
        Gallery::get(&self.ui).set_content_y(0.0);
        self.draw();
        self.load();
    }

    fn search(&self) {
        let typed = Gallery::get(&self.ui).get_search().trim().to_owned();
        if self.state.borrow().filters.search != typed {
            self.change_filters(|filters, _| filters.search = typed);
        }
    }

    fn reload(&self) {
        self.state.borrow_mut().focus_after_load();
        self.load();
    }

    fn clear_filters(&self) {
        self.timers.search.stop();
        Gallery::get(&self.ui).set_search(SharedString::default());
        self.state.borrow_mut().focus_after_load();
        self.change_filters(|filters, _| *filters = Filters::default());
    }

    fn connect_models(&self) {
        let shown = Gallery::get(&self.ui);
        shown.set_cards(self.models.cards.model());
        shown.set_days(self.models.days.model());
        shown.set_sorts(self.models.sorts.model());
        shown.set_kinds(self.models.kinds.model());
        shown.set_periods(self.models.periods.model());
        shown.set_games(self.models.games.model());
        shown.set_shortcuts(self.models.shortcuts.model());
        shown.set_menu(self.models.menu.model());
    }

    fn picker(
        self: &Rc<Self>,
        change: fn(&mut Filters, &[String], usize),
    ) -> impl Fn(i32) + 'static {
        let page = Rc::downgrade(self);
        move |index| {
            with(&page, |page| {
                page.change_filters(|filters, games| change(filters, games, index as usize));
            });
        }
    }

    fn connect_filters(self: &Rc<Self>) {
        let shown = Gallery::get(&self.ui);
        shown.on_pick_sort(self.picker(|filters, _, index| {
            filters.sort = SORTS.get(index).copied().unwrap_or_default();
        }));
        shown.on_pick_kind(self.picker(|filters, _, index| {
            filters.kind = KINDS.get(index).copied().flatten();
        }));
        shown.on_pick_period(self.picker(|filters, _, index| {
            filters.period = PERIODS.get(index).copied().unwrap_or_default();
        }));
        shown.on_pick_game(self.picker(|filters, games, index| {
            let game = index.checked_sub(1).and_then(|index| games.get(index));
            filters.game = game.cloned();
        }));
        shown.on_toggle_favorites(self.handler(|page| {
            page.change_filters(|filters, _| filters.favorites = !filters.favorites);
        }));
        shown.on_clear_filters(self.handler(|page| page.clear_filters()));
        shown.on_reload(self.handler(|page| page.reload()));
        shown.on_searched(self.handler(|page| {
            page.after(&page.timers.search, SEARCH_PAUSE, |page| page.search());
        }));
        let page = Rc::downgrade(self);
        shown.on_look(move |width, top, height| {
            with(&page, |page| page.look(width, Viewport { top, height }));
        });
    }

    fn handler(self: &Rc<Self>, action: fn(&Rc<Self>)) -> impl Fn() + 'static {
        let page = Rc::downgrade(self);
        move || with(&page, action)
    }
}

fn place<T: PartialEq>(choices: &[T], chosen: &T) -> i32 {
    let found = choices.iter().position(|choice| choice == chosen);
    found.unwrap_or_default() as i32
}

fn show_messages(shown: &Gallery<'_>, state: &State, language: Language) {
    let message = |error: &Localized| message(language, error).into();
    let renaming = state.renaming.as_ref();
    let refused = renaming.and_then(|renaming| renaming.error.as_ref());
    let renamed = renaming.map(|renaming| renaming.path.as_str().into());
    let notice = state.notice.as_ref();
    let notice = notice.map(|notice| notice.text(language));
    let trash = state.trash_notice.as_ref();
    let trash = trash.map(|notice| notice.text(language));
    let error = error_shown(state.error.as_ref(), state.list_error.as_ref());
    shown.set_error(error.map(message).unwrap_or_default());
    shown.set_notice(notice.unwrap_or_default().into());
    shown.set_trash_notice(trash.unwrap_or_default().into());
    shown.set_rename_error(refused.map(message).unwrap_or_default());
    shown.set_renaming(renamed.unwrap_or_default());
}

fn state_of(state: &State) -> GalleryState {
    let clips = state.clips.as_ref().map(Vec::len);
    let unreadable = state.list_error.is_some();
    match listed(clips, unreadable, state.filters.hide_clips()) {
        Listed::Unreadable => GalleryState::Unreadable,
        Listed::Loading => GalleryState::Loading,
        Listed::Clips => GalleryState::Clips,
        Listed::NoMatch => GalleryState::NoMatch,
        Listed::NoClips => GalleryState::NoClips,
    }
}

fn read_pictures(
    batch: Vec<Wanted>,
    read: fn(Option<&str>) -> Option<crate::icons::Pixels>,
) -> pictures::Batch {
    let pictures = batch.into_iter().map(|wanted| {
        // One picture that can not be read must not take the others of its batch with it.
        let pixels = catch_unwind(|| read(wanted.thumbnail.as_deref()));
        let pixels = pixels.unwrap_or_else(|_| {
            tracing::error!(clip = wanted.key.0, "lecture de la vignette interrompue");
            None
        });
        (wanted.key, pixels)
    });
    pictures.collect()
}

fn with(page: &Weak<GalleryPage>, action: impl FnOnce(&Rc<GalleryPage>)) {
    if let Some(page) = page.upgrade() {
        action(&page);
    }
}

#[cfg(test)]
mod tests;

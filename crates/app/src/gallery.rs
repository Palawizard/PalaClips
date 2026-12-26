use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::clips::Listing;
use palaclips_app_core::i18n::{Language, text};
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::choices::named;
use palaclips_app_core::view::deletion::Deletion;
use palaclips_app_core::view::filters::{
    Filters, KINDS, PERIODS, SORTS, game_choices, kind_key, period_key, sort_key,
};
use palaclips_app_core::view::gallery::state::{FocusTo, Message, State};
use palaclips_app_core::view::gallery::{Calendar, Listed, Period, counted, listed};
use palaclips_app_core::view::grid::{DAY_HEIGHT, GAP, INSET, Viewport};
use palaclips_app_core::view::menu::{all_favorites, favorite_key};
use palaclips_engine::events::Localized;
use palaclips_engine::library::{Clip, ClipKind, ClipQuery, ClipSort};
use slint::{ComponentHandle, Global, SharedString, Timer};

use crate::menus::Choices;
use crate::pictures::{Holder, Pictures, Thumbnail};
use crate::rows::Rows;
use crate::ui::{Gallery, GalleryCard, GalleryDay, GalleryState, MainWindow, MenuRow};
use crate::window;
use crate::wiring::{after, handler, with};
use crate::worker::{Outcome, Unanswered, Worker, noted};

mod actions;
mod cards;
mod deletion;
mod joining;
pub(crate) mod keys;
mod scene;

use joining::JoinBox;
use scene::Scene;

const SEARCH_PAUSE: Duration = Duration::from_millis(150);
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Models {
    cards: Rows<GalleryCard>,
    days: Rows<GalleryDay>,
    sorts: Choices<ClipSort>,
    kinds: Choices<Option<ClipKind>>,
    periods: Choices<Period>,
    games: Choices<Option<String>>,
    shortcuts: Rows<MenuRow>,
    menu: Rows<MenuRow>,
}

#[derive(Default)]
struct Timers {
    library: Timer,
    search: Timer,
    notice: Timer,
    trash: Timer,
    bar: Timer,
}

pub struct GalleryPage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    shown: Cell<bool>,
    state: RefCell<State>,
    pictures: Rc<Pictures>,
    models: Models,
    timers: Timers,
    joining: Rc<JoinBox>,
    deletion: RefCell<Deletion>,
    bar_waits: Cell<bool>,
}

impl GalleryPage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        pictures: &Rc<Pictures>,
    ) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            shown: Cell::new(false),
            state: RefCell::default(),
            pictures: pictures.clone(),
            models: Models::default(),
            timers: Timers::default(),
            joining: JoinBox::new(ui, core, worker),
            deletion: RefCell::default(),
            bar_waits: Cell::new(false),
        });
        page.connect_models();
        page.connect_filters();
        page.connect_cards();
        page.connect_deletion();
        page
    }

    pub fn show(&self) {
        self.shown.set(true);
        self.refresh();
        self.load();
    }

    pub fn focus_after_load(&self, path: &str) {
        self.state.borrow_mut().focus_on_after_load(path.to_owned());
    }

    pub fn is_renaming(&self) -> bool {
        self.state.borrow().renaming.is_some()
    }

    pub fn throws_away(&self, path: &str) -> bool {
        self.state.borrow().throws_away(path)
    }

    pub fn hide(&self) {
        if self.shown.replace(false) {
            self.timers.notice.stop();
            self.bar_waits.set(false);
            self.joining.close();
            self.keep_unread_error();
            self.throw_waiting();
            self.state.borrow_mut().hidden();
            self.pictures.leave(Holder::Gallery);
            self.models
                .cards
                .update(Vec::new(), |_| (), scene::same_card);
        }
    }

    // The app may stop right after the window, before the worker had time to do it.
    pub fn close(&self) {
        self.keep_unread_error();
        let waiting = self.state.borrow_mut().trash.flush();
        let mut answer = self.core.trash_clips(waiting.clone());
        // The question about these ones leaves with the window.
        answer.without_bin.extend(self.deletion.borrow_mut().take());
        crate::worker::tell_lost(&self.core, &waiting, &answer);
    }

    pub fn refresh(&self) {
        self.draw_deletion();
        if !self.shown.get() {
            return;
        }
        let calendar = self.calendar();
        let (models, language) = (&self.models, calendar.language);
        models.sorts.offer(named(language, &SORTS, sort_key));
        models.kinds.offer(named(language, &KINDS, kind_key));
        models.periods.offer(named(language, &PERIODS, period_key));
        models.shortcuts.replace(scene::shortcut_rows(language));
        self.state.borrow_mut().arrange(&calendar);
        self.draw();
        self.joining.draw();
    }

    pub fn is_shown(&self) -> bool {
        self.shown.get()
    }

    pub fn joining(&self) -> &Rc<JoinBox> {
        &self.joining
    }

    fn calendar(&self) -> Calendar {
        Calendar::now(self.core.language())
    }

    pub fn query(&self) -> ClipQuery {
        self.state.borrow().filters.query(&self.calendar())
    }

    pub fn library_changed(self: &Rc<Self>, change: LibraryChange) {
        if !self.shown.get() {
            return;
        }
        let wait = self.state.borrow_mut().library.push(change, Instant::now());
        after(&Rc::downgrade(self), &self.timers.library, wait, |page| {
            let changed = page.state.borrow_mut().library.take(Instant::now());
            if changed.is_some() {
                page.load();
            }
        });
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
        window::tell(vec![error]);
    }

    pub fn tell(&self, error: Localized) {
        self.keep_unread_error();
        self.state.borrow_mut().error = Some(error);
        self.draw();
    }

    fn keep_unread_error(&self) {
        let unread = self.state.borrow_mut().unread_error();
        if let Some(error) = unread {
            self.core.keep_failure(error);
        }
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
            shown.set_selection_bar(selected > 0 && !self.bar_waits.get());
            let favorites = selected > 0 && all_favorites(&state.selected());
            shown.set_selected_favorites(favorites);
            shown.set_selected_favorite_label(text(language, favorite_key(favorites)).into());
            show_messages(&shown, &state, language);
            self.show_filters(&shown, &state, language);
        }
        self.draw_cards(&calendar);
    }

    fn show_filters(&self, shown: &Gallery<'_>, state: &State, language: Language) {
        let (filters, models) = (&state.filters, &self.models);
        shown.set_sort(models.sorts.place(&filters.sort));
        shown.set_kind(models.kinds.place(&filters.kind));
        shown.set_period(models.periods.place(&filters.period));
        shown.set_favorites(filters.favorites);
        let games = game_choices(language, &state.games, filters.game.as_ref());
        models.games.offer(games);
        shown.set_game(models.games.place(&filters.game));
    }

    fn draw_cards(&self, calendar: &Calendar) {
        let config = self.core.config();
        let shown = Gallery::get(&self.ui);
        let state = self.state.borrow();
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
        let thumbnails: Vec<Thumbnail> = near.iter().map(|clip| Thumbnail::from(*clip)).collect();
        self.pictures.show(Holder::Gallery, &thumbnails);
        let cards = placed.iter().zip(&near).zip(&thumbnails);
        let cards = cards.map(|((place, clip), thumbnail)| {
            let selected = state.selection.has(&clip.path);
            scene.card(clip, place, self.pictures.of(thumbnail), selected)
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
    }

    pub fn pictures_read(&self) {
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

    fn change_filters(&self, change: impl FnOnce(&mut Filters)) {
        self.state.borrow_mut().change_filters(change);
        Gallery::get(&self.ui).set_content_y(0.0);
        self.draw();
        self.load();
    }

    fn search(&self) {
        let typed = Gallery::get(&self.ui).get_search().trim().to_owned();
        if self.state.borrow().filters.search != typed {
            self.change_filters(|filters| filters.search = typed);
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
        self.change_filters(|filters| *filters = Filters::default());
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

    fn picker<T: Clone + 'static>(
        self: &Rc<Self>,
        choices: fn(&Models) -> &Choices<T>,
        change: fn(&mut Filters, T),
    ) -> impl Fn(i32) + 'static {
        let page = Rc::downgrade(self);
        move |index| {
            with(&page, |page| {
                if let Some(picked) = choices(&page.models).at(index) {
                    page.change_filters(|filters| change(filters, picked));
                }
            });
        }
    }

    fn connect_filters(self: &Rc<Self>) {
        let shown = Gallery::get(&self.ui);
        shown
            .on_pick_sort(self.picker(|models| &models.sorts, |filters, sort| filters.sort = sort));
        shown
            .on_pick_kind(self.picker(|models| &models.kinds, |filters, kind| filters.kind = kind));
        shown.on_pick_period(self.picker(
            |models| &models.periods,
            |filters, period| filters.period = period,
        ));
        shown
            .on_pick_game(self.picker(|models| &models.games, |filters, game| filters.game = game));
        shown.on_toggle_favorites(handler(self, |page| {
            page.change_filters(|filters| filters.favorites = !filters.favorites);
        }));
        shown.on_clear_filters(handler(self, |page| page.clear_filters()));
        shown.on_reload(handler(self, |page| page.reload()));
        shown.on_searched(handler(self, |page| {
            after(
                &Rc::downgrade(page),
                &page.timers.search,
                SEARCH_PAUSE,
                |page| page.search(),
            );
        }));
        let page = Rc::downgrade(self);
        shown.on_look(move |width, top, height| {
            with(&page, |page| page.look(width, Viewport { top, height }));
        });
    }
}

fn show_messages(shown: &Gallery<'_>, state: &State, language: Language) {
    let message = |error: &Localized| message(language, error).into();
    let renaming = state.renaming.as_ref();
    let refused = renaming.and_then(|renaming| renaming.error.as_ref());
    let renamed = renaming.map(|renaming| renaming.path.as_str().into());
    let (mut error, mut notice, mut trash) =
        <(SharedString, SharedString, SharedString)>::default();
    match state.message() {
        Some(Message::Trash(told)) => trash = told.text(language).into(),
        Some(Message::Error(told)) => error = message(told),
        Some(Message::Notice(told)) => notice = told.text(language).into(),
        None => {}
    }
    shown.set_error(error);
    shown.set_notice(notice);
    shown.set_trash_notice(trash);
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

#[cfg(test)]
mod tests;

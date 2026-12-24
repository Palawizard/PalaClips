use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::clips::Listing;
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::filters::{Filters, game_choices};
use palaclips_app_core::view::format::clock;
use palaclips_app_core::view::gallery::{Calendar, card_description, clip_title};
use palaclips_app_core::view::grid::{PlacedCard, Viewport};
use palaclips_app_core::view::library::PendingRefresh;
use palaclips_app_core::view::picker::{Move, Picker, card_detail};
use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;
use slint::language::KeyEvent;
use slint::platform::Key;
use slint::{ComponentHandle, Global, Timer};

use crate::keys::{arrow, is};
use crate::menus::Choices;
use crate::pictures::{Holder, Picture, Pictures, Thumbnail};
use crate::rows::Rows;
use crate::ui::{ClipPicker, MainWindow, PickerCard};
use crate::window;
use crate::wiring::{after, handler, indexed, on};
use crate::worker::{Worker, noted};

const SEARCH_PAUSE: Duration = Duration::from_millis(150);

// The clips to choose from, in a box above the compression page.
pub struct PickerBox {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    open: Cell<bool>,
    // The focus is on a card.
    held: Cell<bool>,
    pub(super) state: RefCell<Picker>,
    pictures: Rc<Pictures>,
    cards: Rows<PickerCard>,
    games: Choices<Option<String>>,
    search: Timer,
    library: RefCell<PendingRefresh>,
    refresh: Timer,
}

impl PickerBox {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        pictures: &Rc<Pictures>,
    ) -> Rc<Self> {
        let picker = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            open: Cell::default(),
            held: Cell::default(),
            state: RefCell::default(),
            pictures: pictures.clone(),
            cards: Rows::default(),
            games: Choices::default(),
            search: Timer::default(),
            library: RefCell::default(),
            refresh: Timer::default(),
        });
        let shown = ClipPicker::get(ui);
        shown.set_cards(picker.cards.model());
        shown.set_games(picker.games.model());
        picker.connect();
        picker
    }

    pub fn open(&self) {
        if self.open.replace(true) {
            return;
        }
        let request = self.state.borrow_mut().open();
        let shown = ClipPicker::get(&self.ui);
        shown.set_search(self.state.borrow().filters.search.as_str().into());
        shown.set_content_y(0.0);
        shown.set_open(true);
        self.draw();
        self.load(request);
    }

    pub fn close(&self) {
        if self.open.replace(false) {
            self.held.set(false);
            self.search.stop();
            self.refresh.stop();
            self.library.borrow_mut().cancel();
            self.pictures.leave(Holder::Picker);
            self.cards.replace(Vec::new());
            ClipPicker::get(&self.ui).set_open(false);
        }
    }

    pub fn library_changed(self: &Rc<Self>, change: LibraryChange) {
        if !self.open.get() {
            return;
        }
        let wait = self.library.borrow_mut().push(change, Instant::now());
        after(&Rc::downgrade(self), &self.refresh, wait, |picker| {
            if picker.library.borrow_mut().take(Instant::now()).is_some() {
                let request = picker.state.borrow_mut().ask();
                picker.load(request);
            }
        });
    }

    fn load(&self, request: u64) {
        let calendar = self.calendar();
        let query = self.state.borrow().filters.query(&calendar);
        self.worker.run(
            move |core| noted(core.clip_listing(&query), "choix des clips"),
            move |answer| {
                window::with_page(|page| page.compress().picker().loaded(request, answer));
            },
        );
    }

    pub(super) fn loaded(&self, request: u64, answer: Result<Listing, Localized>) {
        if !self.open.get() {
            return;
        }
        let moved = self.state.borrow_mut().loaded(request, answer);
        let held = self.held.get();
        // Elsewhere, the list stays where it was scrolled to.
        if held && moved {
            self.state.borrow_mut().show_focus();
        }
        self.draw();
        if held {
            self.give_focus();
        }
    }

    fn calendar(&self) -> Calendar {
        Calendar::now(self.core.language())
    }

    // The clip under the focus may have left the list.
    fn give_focus(&self) {
        let shown = ClipPicker::get(&self.ui);
        if self.state.borrow().placed().is_empty() {
            self.held.set(false);
            shown.set_search_requests(shown.get_search_requests().wrapping_add(1));
        } else {
            shown.set_content_y(-self.state.borrow().view.top);
            shown.set_wants_focus(true);
            shown.set_focus_requests(shown.get_focus_requests().wrapping_add(1));
        }
    }

    pub fn draw(&self) {
        if !self.open.get() {
            return;
        }
        let calendar = self.calendar();
        let language = calendar.language;
        let shown = ClipPicker::get(&self.ui);
        {
            let state = self.state.borrow();
            let games = game_choices(language, &state.games, state.filters.game.as_ref());
            self.games.offer(games);
            shown.set_game(self.games.place(&state.filters.game));
            shown.set_favorites(state.filters.favorites);
            shown.set_total(state.listed().len() as i32);
            shown.set_nothing(state.finds_nothing());
            let error = state.error.as_ref();
            let error = error.map(|error| message(language, error).into());
            shown.set_error(error.unwrap_or_default());
            shown.set_summary(state.summary(language).into());
            shown.set_add_label(state.add_label(language).into());
            shown.set_ready(state.picked().next().is_some());
        }
        self.draw_cards(&calendar);
    }

    fn draw_cards(&self, calendar: &Calendar) {
        let shown = ClipPicker::get(&self.ui);
        let state = self.state.borrow();
        let placed = state.placed();
        let near = placed
            .iter()
            .filter_map(|place| Some((place, state.listed().get(place.index)?)));
        let near: Vec<(&PlacedCard, &Clip)> = near.collect();
        let thumbnails: Vec<Thumbnail> = near.iter().map(|(_, clip)| (*clip).into()).collect();
        self.pictures.show(Holder::Picker, &thumbnails);
        let cards = near.iter().zip(&thumbnails);
        let cards = cards.map(|((place, clip), thumbnail)| {
            let picked = state.is_picked(clip);
            card(calendar, clip, place, self.pictures.of(thumbnail), picked)
        });
        let cards = cards.collect();
        if let Some(layout) = state.layout() {
            shown.set_card_width(layout.width);
            shown.set_card_height(layout.height);
        }
        shown.set_grid_height(state.height());
        shown.set_tab_stop(state.tab_stop(&placed) as i32);
        shown.set_focused(state.focus() as i32);
        // A card made again at another place takes back the focus it had.
        shown.set_wants_focus(self.held.get());
        self.cards
            .update(cards, |card| card.path.clone(), PickerCard::eq);
    }

    pub fn pictures_read(&self) {
        if self.open.get() {
            self.draw_cards(&self.calendar());
        }
    }

    fn look(&self, width: f32, view: Viewport) {
        self.state.borrow_mut().look(width, view);
        if self.open.get() {
            self.draw_cards(&self.calendar());
        }
    }

    fn change_filters(&self, change: impl FnOnce(&mut Filters)) {
        let request = self.state.borrow_mut().change_filters(change);
        ClipPicker::get(&self.ui).set_content_y(0.0);
        self.draw();
        self.load(request);
    }

    fn search(&self) {
        let typed = ClipPicker::get(&self.ui).get_search().trim().to_owned();
        if self.open.get() && self.state.borrow().filters.search != typed {
            self.change_filters(|filters| filters.search = typed);
        }
    }

    fn toggle(&self, index: usize, whole_range: bool) {
        self.state.borrow_mut().toggle(index, whole_range);
        self.draw();
    }

    fn key(&self, index: usize, event: &KeyEvent) -> bool {
        let Some(command) = command(event) else {
            return false;
        };
        match command {
            Command::Go(to) => {
                self.state.borrow_mut().go(to);
                self.draw();
                self.give_focus();
            }
            _ if event.repeat => {}
            Command::Toggle { whole_range } => self.toggle(index, whole_range),
            Command::PickAll => {
                self.state.borrow_mut().pick_all();
                self.draw();
            }
            Command::Add => self.add(),
        }
        true
    }

    fn add(&self) {
        let picked = self.state.borrow();
        let picked: Vec<String> = picked.picked().map(|clip| clip.path.clone()).collect();
        if !picked.is_empty() {
            self.close();
            window::with_page(|page| page.compress().add_files(picked));
        }
    }

    fn connect(self: &Rc<Self>) {
        let shown = ClipPicker::get(&self.ui);
        let picker = Rc::downgrade(self);
        on!(shown, picker, on_look, |picker, width, top, height| {
            picker.look(width, Viewport { top, height });
        });
        on!(shown, picker, on_pick_game, |picker, index| {
            if let Some(game) = picker.games.at(index) {
                picker.change_filters(|filters| filters.game = game);
            }
        });
        on!(shown, picker, on_toggle, |picker, index, whole_range| {
            picker.toggle(index as usize, whole_range);
        });
        on!(shown, picker, on_key, |picker, index, event| {
            picker.key(index as usize, &event)
        });
        shown.on_searched(handler(self, |picker| {
            let weak = Rc::downgrade(picker);
            after(&weak, &picker.search, SEARCH_PAUSE, |picker| {
                picker.search()
            });
        }));
        shown.on_toggle_favorites(handler(self, |picker| {
            picker.change_filters(|filters| filters.favorites = !filters.favorites);
        }));
        shown.on_focus_card(indexed(self, |picker, index| {
            picker.held.set(true);
            picker.state.borrow_mut().took_focus(index);
            picker.draw_cards(&picker.calendar());
        }));
        shown.on_leave_card(indexed(self, |picker, index| {
            if picker.state.borrow().focus() == index {
                picker.held.set(false);
                ClipPicker::get(&picker.ui).set_wants_focus(false);
            }
        }));
        shown.on_add(handler(self, |picker| picker.add()));
        shown.on_close(handler(self, |picker| picker.close()));
    }
}

fn card(
    calendar: &Calendar,
    clip: &Clip,
    place: &PlacedCard,
    picture: Picture,
    picked: bool,
) -> PickerCard {
    PickerCard {
        path: clip.path.as_str().into(),
        index: place.index as i32,
        x: place.x,
        y: place.y,
        title: clip_title(calendar.language, clip).into(),
        detail: card_detail(calendar, clip).into(),
        duration: clock(clip.duration_secs).into(),
        label: card_description(calendar, clip).into(),
        thumbnail: picture.image,
        waiting: picture.waits,
        picked,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Go(Move),
    Toggle { whole_range: bool },
    PickAll,
    Add,
}

fn command(event: &KeyEvent) -> Option<Command> {
    let held = &event.modifiers;
    if held.alt || held.meta {
        return None;
    }
    if let Some(step) = arrow(event) {
        return Some(Command::Go(Move::Step(step)));
    }
    let letter = event.text.to_lowercase();
    match letter.as_str() {
        "a" if held.control => Some(Command::PickAll),
        " " => Some(Command::Toggle {
            whole_range: held.shift,
        }),
        _ if is(event, Key::Home) => Some(Command::Go(Move::First)),
        _ if is(event, Key::End) => Some(Command::Go(Move::Last)),
        _ if is(event, Key::Return) => Some(Command::Add),
        _ => None,
    }
}

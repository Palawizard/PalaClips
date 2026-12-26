use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::capture::previews::{Asked, Previews, Started};
use palaclips_app_core::view::capture::{
    Board, Card, CardKind, CardState, board, captured_target, card_description, card_label,
    offers_preview, placeholder_key, preview_label, with_target,
};
use palaclips_app_core::view::destination::{Destination, View};
use palaclips_app_core::view::last_list::LastList;
use palaclips_app_core::view::settings::restarts::title_key;
use palaclips_app_core::view::steps::neighbour_in_rows;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::CaptureTarget;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::Localized;
use slint::language::KeyEvent;
use slint::{ComponentHandle, Global, Image, Timer};

use crate::app_icons::AppIcons;
use crate::draft::{Owner, PageDraft};
use crate::keys::arrow;
use crate::rows::Rows;
use crate::ui::{Capture, CaptureCard, MainWindow};
use crate::wiring::on;
use crate::worker::{Worker, noted};
use crate::{desktop, window};
use system::Shown;

mod system;
#[cfg(test)]
mod tests;

// Windows sends the first picture of a preview at once.
const FIRST_FRAME: Duration = Duration::from_secs(3);

#[derive(Default)]
struct State {
    targets: LastList<TargetInfo>,
    previews: Previews<Image>,
    focused: Option<String>,
    in_background: bool,
    minimized: bool,
    request: u64,
}

impl State {
    fn ask(&mut self) -> u64 {
        self.request += 1;
        self.request
    }
}

#[derive(Default)]
struct Models {
    monitors: Rows<CaptureCard>,
    windows: Rows<CaptureCard>,
}

pub struct CapturePage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    icons: Rc<AppIcons>,
    shown: Cell<bool>,
    // The first launch asks for a screen alone, and keeps each answer at once.
    screens_only: Cell<bool>,
    draft: PageDraft,
    state: RefCell<State>,
    models: Models,
}

impl CapturePage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        icons: &Rc<AppIcons>,
    ) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            icons: icons.clone(),
            shown: Cell::default(),
            screens_only: Cell::default(),
            draft: PageDraft::new(core, worker, Owner::Capture),
            state: RefCell::default(),
            models: Models::default(),
        });
        let title = title_key(&Destination::page(View::Capture));
        Capture::get(ui).set_restarts(title.into());
        page.connect();
        page
    }

    pub fn draft(&self) -> &PageDraft {
        &self.draft
    }

    pub fn show_the_screens(&self) {
        self.screens_only.set(true);
        self.open();
    }

    pub fn targets(&self) -> Vec<TargetInfo> {
        self.state.borrow().targets.items().to_vec()
    }

    pub fn show(&self) {
        self.screens_only.set(false);
        self.open();
    }

    fn open(&self) {
        if !self.shown.replace(true) {
            self.draft.forget_the_messages();
        }
        self.list();
        self.refresh();
    }

    pub fn hide(&self) {
        if !self.shown.replace(false) {
            return;
        }
        self.state.borrow_mut().previews.forget_the_pictures();
        self.watch();
    }

    pub fn set_rate(&self, rate: LevelRate) {
        let focused = rate == LevelRate::Focused;
        {
            let mut state = self.state.borrow_mut();
            state.in_background = !focused;
            state.minimized = rate == LevelRate::Off;
        }
        if !self.shown.get() {
            return;
        }
        if focused {
            self.list();
        }
        self.watch();
        self.refresh();
    }

    pub fn refresh(&self) {
        if self.shown.get() {
            self.draw();
        }
    }

    fn connect(self: &Rc<Self>) {
        let shown = Capture::get(&self.ui);
        shown.set_monitors(self.models.monitors.model());
        shown.set_windows(self.models.windows.model());
        let page = Rc::downgrade(self);
        on!(shown, page, on_set_cursor, |page, shown| page
            .draft
            .edit(|config| config.video.capture_cursor = shown));
        on!(shown, page, on_set_border, |page, shown| page
            .draft
            .edit(|config| config.video.draw_border = shown));
        on!(shown, page, on_choose, |page, key| page.choose(&key));
        on!(shown, page, on_preview, |page, key| page.preview(&key));
        on!(shown, page, on_focus_card, |page, key| page
            .focus_card(&key));
        on!(shown, page, on_step, |page, index, event, columns| page
            .step(index, &event, columns));
    }

    fn board(&self) -> Board {
        let state = self.state.borrow();
        let status = self.core.status().unwrap_or_default();
        let captured = captured_target(self.draft.armed(), &status, &self.core.captured_config());
        let mut board = board(
            state.targets.items(),
            &self.draft.config(),
            captured.as_ref(),
            self.core.language(),
        );
        if self.screens_only.get() {
            board.windows.clear();
        }
        board
    }

    fn choose(&self, key: &str) {
        let board = self.board();
        if board.selected.as_deref() == Some(key) {
            return;
        }
        if let Some(card) = board.card(key) {
            let config = with_target(&self.draft.config(), card);
            if self.screens_only.get() {
                self.draft.commit(&config, |_| {});
            } else {
                self.draft.change(&config);
            }
        }
    }

    fn preview(&self, key: &str) {
        self.state.borrow_mut().previews.ask_for(key);
        self.watch();
        self.refresh();
    }

    fn focus_card(&self, key: &str) {
        self.state.borrow_mut().focused = Some(key.to_owned());
        self.refresh();
    }

    fn step(&self, index: i32, event: &KeyEvent, columns: i32) -> bool {
        let Some(step) = arrow(event) else {
            return false;
        };
        let rows = self.board().rows(usize::try_from(columns).unwrap_or(1));
        let from = usize::try_from(index).unwrap_or_default();
        self.ask_focus(neighbour_in_rows(&rows, from, step));
        true
    }

    fn ask_focus(&self, index: usize) {
        let shown = Capture::get(&self.ui);
        shown.set_wanted(index as i32);
        shown.set_focus_requests(shown.get_focus_requests().wrapping_add(1));
    }

    // The buttons leave with the bar: the focus goes back to the cards.
    pub fn draft_ended(&self) {
        let tab_stop = Capture::get(&self.ui).get_tab_stop();
        self.ask_focus(usize::try_from(tab_stop).unwrap_or_default());
    }

    pub fn list(&self) {
        let request = self.state.borrow_mut().ask();
        self.worker.run(
            |_| noted(desktop::targets(), "monitors and windows"),
            move |answer| {
                window::with_page(|page| {
                    page.capture().listed(request, answer);
                    page.onboarding().refresh();
                });
            },
        );
    }

    fn listed(&self, request: u64, answer: Result<Vec<TargetInfo>, Localized>) {
        if self.state.borrow().request != request {
            return;
        }
        self.state.borrow_mut().targets.answered(answer);
        let board = self.board();
        self.state.borrow_mut().previews.listed(&board);
        self.load_icons();
        self.watch();
        self.refresh();
    }

    fn load_icons(&self) {
        for card in &self.board().windows {
            if let (Some(exe), Some(process_id)) = (&card.exe, card.process_id) {
                self.icons.ask(exe, process_id);
            }
        }
    }

    fn watch(&self) {
        let board = self.board();
        let mut state = self.state.borrow_mut();
        // The first launch stays open next to the screens it asks about.
        let seen = !state.in_background || (self.screens_only.get() && !state.minimized);
        let looked_at = self.shown.get() && seen;
        let moves = state.previews.follow(&board, looked_at);
        drop(state);
        moves.stop.into_iter().for_each(|id| self.stop(id));
        for asked in moves.start {
            if let Some(card) = board.card(&asked.key) {
                self.start(card.target.clone(), asked);
            }
        }
    }

    fn start(&self, target: CaptureTarget, asked: Asked) {
        let of = asked.clone();
        let frames = Box::new(move |shown: Shown| {
            let asked = of.clone();
            crate::app::on_main_thread(move || {
                window::with_page(|page| page.capture().previewed(&asked, shown));
            });
        });
        self.worker.run(
            move |core| system::start_for_the_window(core, &target, frames),
            move |answer| window::with_page(|page| page.capture().started(asked, answer)),
        );
    }

    fn stop(&self, id: u32) {
        self.worker.run(
            move |core| {
                system::stop_preview(core, id);
                Some(())
            },
            |_| {},
        );
    }

    fn started(&self, asked: Asked, answer: Result<u32, Localized>) {
        let started = self.state.borrow_mut().previews.started(&asked, answer);
        match started {
            Started::Runs => Timer::single_shot(FIRST_FRAME, move || {
                window::with_page(|page| page.capture().give_up_on(&asked));
            }),
            Started::Refused(error) => self.without_a_picture(&asked.key, &error.to_string()),
            Started::Unwanted(id) => {
                if let Some(id) = id {
                    self.stop(id);
                }
                self.watch();
            }
        }
        self.refresh();
    }

    fn give_up_on(&self, asked: &Asked) {
        let waits = self.state.borrow_mut().previews.waits_for_a_picture(asked);
        if waits {
            self.without_a_picture(&asked.key, "no image received");
            self.refresh();
        }
    }

    fn without_a_picture(&self, key: &str, reason: &str) {
        let board = self.board();
        let card = board.card(key);
        let source = card.map(|card| card.exe.as_deref().unwrap_or(&card.name));
        if self.state.borrow_mut().previews.without_a_picture(key) {
            tracing::warn!(source, reason, "preview not available");
        }
    }

    fn previewed(&self, asked: &Asked, shown: Shown) {
        let mut state = self.state.borrow_mut();
        if !state.previews.is_followed(asked) {
            return;
        }
        match shown {
            Shown::Picture(pixels) => {
                state.previews.pictured(asked, Image::from_rgba8(pixels));
                drop(state);
            }
            Shown::Unreadable => {
                drop(state);
                self.without_a_picture(&asked.key, "unreadable image");
            }
            // The window was closed, or the screen unplugged: its card goes with the next list.
            Shown::Closed => {
                let ended = state.previews.ended(asked);
                drop(state);
                ended.into_iter().for_each(|id| self.stop(id));
                self.without_a_picture(&asked.key, "source closed");
                self.list();
            }
        }
        self.refresh();
    }

    fn draw(&self) {
        let board = self.board();
        let state = self.state.borrow();
        let shown = Capture::get(&self.ui);
        let language = self.core.language();
        let config = self.draft.config();
        shown.set_ready(state.targets.is_known());
        let list_error = state.targets.error().map(|error| message(language, error));
        shown.set_list_error(list_error.unwrap_or_default().into());
        shown.set_cursor(config.video.capture_cursor);
        shown.set_border(config.video.draw_border);
        shown.set_recording(self.draft.recording());
        if !self.screens_only.get() {
            self.draft.draw_footer(&self.ui);
        }
        let focus = board.focus_key(state.focused.as_deref());
        let tab_stop = focus.and_then(|key| board.index_of(&key)).unwrap_or(0);
        shown.set_tab_stop(tab_stop as i32);
        let row = |index: usize, card: &Card| self.row(&state, &board, index, card);
        let monitors: Vec<CaptureCard> = board
            .monitors
            .iter()
            .enumerate()
            .map(|(index, card)| row(index, card))
            .collect();
        let first = monitors.len();
        let windows: Vec<CaptureCard> = board
            .windows
            .iter()
            .enumerate()
            .map(|(index, card)| row(first + index, card))
            .collect();
        drop(state);
        let key = |card: &CaptureCard| card.key.clone();
        self.models.monitors.update(monitors, key, CaptureCard::eq);
        self.models.windows.update(windows, key, CaptureCard::eq);
    }

    fn row(&self, state: &State, board: &Board, index: usize, card: &Card) -> CaptureCard {
        let language = self.core.language();
        let frame = state.previews.picture(&card.key).cloned();
        let live = card.state == CardState::Live && state.previews.live().contains(&card.key);
        let failed = state.previews.has_failed(&card.key);
        let capturing = board.capturing.as_deref() == Some(card.key.as_str());
        CaptureCard {
            key: card.key.as_str().into(),
            index: index as i32,
            name: card.name.as_str().into(),
            detail: card.detail.as_str().into(),
            label: card_label(language, card).into(),
            description: card_description(language, capturing).into(),
            placeholder: placeholder_key(card, failed)
                .map(|key| text(language, key))
                .unwrap_or_default()
                .into(),
            live: live && frame.is_some(),
            frame: frame.unwrap_or_default(),
            icon: card
                .exe
                .as_deref()
                .map(|exe| self.icons.get(exe))
                .unwrap_or_default(),
            monitor: card.kind == CardKind::Monitor,
            selected: board.selected.as_deref() == Some(card.key.as_str()),
            capturing,
            offers_preview: offers_preview(card, state.previews.live()),
            preview_label: preview_label(language, card).into(),
        }
    }
}

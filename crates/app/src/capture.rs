use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::{render, text};
use palaclips_app_core::view::capture::{
    Board, Card, CardKind, CardState, board, card_label, offers_preview, placeholder_key,
    preview_label, with_preview, with_target,
};
use palaclips_app_core::view::listed::Listed;
use palaclips_app_core::view::steps::neighbour_in_rows;
use palaclips_engine::EngineConfig;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::events::{EngineState, Localized};
use slint::language::KeyEvent;
use slint::{ComponentHandle, Global, Image, Timer};

use crate::app_icons::AppIcons;
use crate::draft::{Owner, PageDraft};
use crate::icons::Pixels;
use crate::keys::arrow;
use crate::rows::Rows;
use crate::ui::{Capture, CaptureCard, MainWindow};
use crate::worker::{Worker, noted};
use crate::{desktop, window};

mod system;
#[cfg(test)]
mod tests;

// Windows sends the first picture of a preview at once.
const FIRST_FRAME: Duration = Duration::from_secs(3);

#[derive(Default)]
struct State {
    targets: Listed<TargetInfo>,
    live: Vec<String>,
    // No number yet while the preview starts.
    running: HashMap<String, Option<u32>>,
    frames: HashMap<String, Image>,
    failed: HashSet<String>,
    focused: Option<String>,
    in_background: bool,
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
            draft: PageDraft::new(core, worker, Owner::Capture),
            state: RefCell::default(),
            models: Models::default(),
        });
        page.connect();
        page
    }

    pub fn draft(&self) -> &PageDraft {
        &self.draft
    }

    pub fn show(&self) {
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
        self.state.borrow_mut().frames.clear();
        self.watch();
    }

    pub fn set_focused(&self, focused: bool) {
        self.state.borrow_mut().in_background = !focused;
        if !self.shown.get() {
            return;
        }
        if focused {
            self.list();
        }
        self.watch();
        self.refresh();
    }

    pub fn engine_state(&self, state: EngineState) {
        self.draft.engine_state(state);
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
        macro_rules! on {
            ($connect:ident, |$page:ident $(, $argument:ident)*| $action:expr) => {{
                let page = page.clone();
                shown.$connect(move |$($argument),*| match page.upgrade() {
                    Some($page) => $action,
                    None => Default::default(),
                });
            }};
        }
        on!(on_set_cursor, |page, shown| page
            .change(|config| config.video.capture_cursor = shown));
        on!(on_set_border, |page, shown| page
            .change(|config| config.video.draw_border = shown));
        on!(on_choose, |page, key| page.choose(&key));
        on!(on_preview, |page, key| page.preview(&key));
        on!(on_focus_card, |page, key| page.focus_card(&key));
        on!(on_step, |page, index, event, columns| page
            .step(index, &event, columns));
        on!(on_apply, |page| page.end_draft(true));
        on!(on_discard, |page| page.end_draft(false));
    }

    fn board(&self) -> Board {
        let state = self.state.borrow();
        board(
            state.targets.items(),
            &self.draft.config(),
            &self.draft.saved(),
            self.draft.armed(),
            self.core.language(),
        )
    }

    fn change(&self, change: impl FnOnce(&mut EngineConfig)) {
        let mut config = self.draft.config();
        change(&mut config);
        self.draft.change(&config);
    }

    fn choose(&self, key: &str) {
        let board = self.board();
        if board.selected.as_deref() == Some(key) {
            return;
        }
        if let Some(card) = board.card(key) {
            self.draft.change(&with_target(&self.draft.config(), card));
        }
    }

    fn preview(&self, key: &str) {
        let live = with_preview(&self.state.borrow().live, key);
        self.state.borrow_mut().live = live;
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
    fn end_draft(&self, applies: bool) {
        if applies {
            self.draft.apply();
        } else {
            self.draft.cancel();
        }
        let tab_stop = Capture::get(&self.ui).get_tab_stop();
        self.ask_focus(usize::try_from(tab_stop).unwrap_or_default());
    }

    fn list(&self) {
        let request = self.state.borrow_mut().ask();
        self.worker.run(
            |_| noted(desktop::targets(), "écrans et fenêtres"),
            move |answer| window::with_page(|page| page.capture().listed(request, answer)),
        );
    }

    fn listed(&self, request: u64, answer: Result<Vec<TargetInfo>, Localized>) {
        if self.state.borrow().request != request {
            return;
        }
        self.state.borrow_mut().targets.answered(answer);
        let live = self.board().live(&self.state.borrow().live);
        self.state.borrow_mut().live = live;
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

    // Previews only run for a page that is looked at.
    fn watch(&self) {
        let board = self.board();
        let mut state = self.state.borrow_mut();
        let looked_at = self.shown.get() && !state.in_background;
        let wanted: Vec<String> = if looked_at {
            let known = |key: &&String| board.card(key).is_some();
            state.live.iter().filter(known).cloned().collect()
        } else {
            Vec::new()
        };
        let stopped: Vec<String> = state
            .running
            .keys()
            .filter(|key| !wanted.contains(key))
            .cloned()
            .collect();
        for key in stopped {
            if let Some(Some(id)) = state.running.remove(&key) {
                self.stop(id);
            }
        }
        let started: Vec<String> = wanted
            .into_iter()
            .filter(|key| !state.running.contains_key(key))
            .collect();
        for key in started {
            if let Some(card) = board.card(&key) {
                state.running.insert(key, None);
                self.start(card);
            }
        }
    }

    fn start(&self, card: &Card) {
        let target = card.target.clone();
        let key = card.key.clone();
        let shown = key.clone();
        let frames = Box::new(move |pixels: Pixels| {
            let key = shown.clone();
            crate::app::on_main_thread(move || {
                window::with_page(|page| page.capture().frame(&key, pixels));
            });
        });
        self.worker.run(
            move |core| system::start_for_the_window(core, &target, frames),
            move |answer| window::with_page(|page| page.capture().started(&key, answer)),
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

    fn started(&self, key: &str, answer: Result<u32, Localized>) {
        let waited = matches!(self.state.borrow().running.get(key), Some(None));
        match answer {
            Ok(id) if waited => {
                let running = Some(id);
                let mut state = self.state.borrow_mut();
                state.running.insert(key.to_owned(), running);
                drop(state);
                let key = key.to_owned();
                Timer::single_shot(FIRST_FRAME, move || {
                    window::with_page(|page| page.capture().give_up_on(&key, running));
                });
            }
            Ok(id) => self.stop(id),
            Err(error) => {
                self.state.borrow_mut().running.remove(key);
                self.without_a_picture(key, &error.to_string());
            }
        }
        self.refresh();
    }

    fn give_up_on(&self, key: &str, running: Option<u32>) {
        let state = self.state.borrow();
        let runs = state.running.get(key) == Some(&running);
        let waits = runs && !state.frames.contains_key(key);
        drop(state);
        if waits {
            self.without_a_picture(key, "aucune image reçue");
            self.refresh();
        }
    }

    // One line per card: a preview is asked again each time the window comes back to the front.
    fn without_a_picture(&self, key: &str, reason: &str) {
        let board = self.board();
        let card = board.card(key);
        let source = card.map(|card| card.exe.as_deref().unwrap_or(&card.name));
        if self.state.borrow_mut().failed.insert(key.to_owned()) {
            tracing::warn!(source, reason, "aperçu indisponible");
        }
    }

    fn frame(&self, key: &str, pixels: Pixels) {
        let mut state = self.state.borrow_mut();
        if !state.running.contains_key(key) {
            return;
        }
        state.failed.remove(key);
        let picture = Image::from_rgba8(pixels);
        state.frames.insert(key.to_owned(), picture);
        drop(state);
        self.refresh();
    }

    fn draw(&self) {
        let board = self.board();
        let state = self.state.borrow();
        let shown = Capture::get(&self.ui);
        let language = self.core.language();
        let config = self.draft.config();
        let footer = self.draft.footer();
        shown.set_ready(state.targets.is_known());
        let list_error = state.targets.error().map(|error| render(language, error));
        shown.set_list_error(list_error.unwrap_or_default().into());
        shown.set_cursor(config.video.capture_cursor);
        shown.set_border(config.video.draw_border);
        shown.set_error(footer.error);
        shown.set_warning(footer.warning);
        shown.set_notice(footer.notice);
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
        let frame = state.frames.get(&card.key).cloned();
        let live = card.state == CardState::Live && state.live.contains(&card.key);
        let failed = state.failed.contains(&card.key);
        CaptureCard {
            key: card.key.as_str().into(),
            index: index as i32,
            name: card.name.as_str().into(),
            detail: card.detail.as_str().into(),
            label: card_label(language, card).into(),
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
            capturing: board.capturing.as_deref() == Some(card.key.as_str()),
            offers_preview: offers_preview(card, &state.live),
            preview_label: preview_label(language, card).into(),
        }
    }
}

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::capture::{
    Board, Card, CardKind, CardState, board, captured_target, card_description, card_label,
    offers_preview, placeholder_key, preview_label, with_preview, with_target,
};
use palaclips_app_core::view::last_list::LastList;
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
use crate::wiring::on;
use crate::worker::{Worker, noted};
use crate::{desktop, window};

mod system;
#[cfg(test)]
mod tests;

// Windows sends the first picture of a preview at once.
const FIRST_FRAME: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Preview {
    // None while it starts.
    id: Option<u32>,
    has_a_picture: bool,
    // Nobody looked at it any more before it had started: it stops as soon as it has.
    abandoned: bool,
}

#[derive(Default)]
struct State {
    targets: LastList<TargetInfo>,
    live: Vec<String>,
    running: HashMap<String, Preview>,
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
        on!(shown, page, on_set_cursor, |page, shown| page
            .change(|config| config.video.capture_cursor = shown));
        on!(shown, page, on_set_border, |page, shown| page
            .change(|config| config.video.draw_border = shown));
        on!(shown, page, on_choose, |page, key| page.choose(&key));
        on!(shown, page, on_preview, |page, key| page.preview(&key));
        on!(shown, page, on_focus_card, |page, key| page
            .focus_card(&key));
        on!(shown, page, on_step, |page, index, event, columns| page
            .step(index, &event, columns));
        on!(shown, page, on_apply, |page| page.end_draft(true));
        on!(shown, page, on_discard, |page| page.end_draft(false));
    }

    fn board(&self) -> Board {
        let state = self.state.borrow();
        let status = self.core.status().unwrap_or_default();
        let captured = captured_target(self.draft.armed(), &status, &self.core.captured_config());
        board(
            state.targets.items(),
            &self.draft.config(),
            captured.as_ref(),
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
        state.running.retain(|key, preview| {
            if wanted.contains(key) {
                return true;
            }
            if let Some(id) = preview.id {
                self.stop(id);
                return false;
            }
            preview.abandoned = true;
            true
        });
        let started: Vec<String> = wanted
            .into_iter()
            .filter(|key| !state.running.contains_key(key))
            .collect();
        for key in started {
            if let Some(card) = board.card(&key) {
                state.running.insert(key, Preview::default());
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
        let mut state = self.state.borrow_mut();
        let expected = state.running.get_mut(key);
        match (expected.filter(|preview| !preview.abandoned), answer) {
            (Some(preview), Ok(id)) => {
                preview.id = Some(id);
                drop(state);
                let key = key.to_owned();
                Timer::single_shot(FIRST_FRAME, move || {
                    window::with_page(|page| page.capture().give_up_on(&key, id));
                });
            }
            (Some(_), Err(error)) => {
                state.running.remove(key);
                drop(state);
                self.without_a_picture(key, &error.to_string());
            }
            (None, answer) => {
                state.running.remove(key);
                drop(state);
                if let Ok(id) = answer {
                    self.stop(id);
                }
                self.watch();
            }
        }
        self.refresh();
    }

    fn give_up_on(&self, key: &str, id: u32) {
        let state = self.state.borrow();
        let preview = state.running.get(key);
        let waits = preview.is_some_and(|preview| preview.id == Some(id) && !preview.has_a_picture);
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
        let mut state = self.state.borrow_mut();
        // The one of an earlier preview would pass for what the source shows now.
        state.frames.remove(key);
        if state.failed.insert(key.to_owned()) {
            tracing::warn!(source, reason, "aperçu indisponible");
        }
    }

    fn frame(&self, key: &str, pixels: Pixels) {
        let mut state = self.state.borrow_mut();
        let preview = state.running.get_mut(key);
        let Some(preview) = preview.filter(|preview| !preview.abandoned) else {
            return;
        };
        preview.has_a_picture = true;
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
        let list_error = state.targets.error().map(|error| message(language, error));
        shown.set_list_error(list_error.unwrap_or_default().into());
        shown.set_cursor(config.video.capture_cursor);
        shown.set_border(config.video.draw_border);
        shown.set_recording(self.draft.recording());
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
            offers_preview: offers_preview(card, &state.live),
            preview_label: preview_label(language, card).into(),
        }
    }
}

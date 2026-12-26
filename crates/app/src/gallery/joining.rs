use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_app_core::AppCore;
use palaclips_app_core::joining::{JoinFinished, JoinProgress};
use palaclips_app_core::view::drafts::file_name;
use palaclips_app_core::view::gallery::{Calendar, Notice};
use palaclips_app_core::view::joining::{JoinLine, Joining};
use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;
use slint::{ComponentHandle, Global};

use super::GalleryPage;
use crate::rows::Rows;
use crate::ui::{Join, JoinRow, MainWindow};
use crate::window;
use crate::wiring::{handler, on};
use crate::worker::{Worker, noted};

// The clips to put end to end, in a box above the gallery.
pub struct JoinBox {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    state: RefCell<Option<Joining>>,
    cancelled: RefCell<Arc<AtomicBool>>,
    rows: Rows<JoinRow>,
}

impl JoinBox {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>, worker: &Rc<Worker>) -> Rc<Self> {
        let joining = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            state: RefCell::default(),
            cancelled: RefCell::default(),
            rows: Rows::default(),
        });
        Join::get(ui).set_rows(joining.rows.model());
        joining.connect();
        joining
    }

    pub fn open(&self, clips: Vec<Clip>) {
        let joining = Joining::new(self.core.next_join(), clips);
        let (id, paths) = (joining.id, joining.paths());
        *self.state.borrow_mut() = Some(joining);
        self.draw();
        Join::get(&self.ui).set_open(true);
        self.worker.run(
            move |core| noted(core.can_join(&paths), &paths.join(", ")),
            move |answer| {
                window::with_page(|page| {
                    let joining = page.gallery().joining();
                    joining.change(id, |state| state.checked(answer));
                });
            },
        );
    }

    // A video being written goes on: only the box that shows it goes away.
    pub fn close(&self) {
        if self.state.take().is_some() {
            Join::get(&self.ui).set_open(false);
        }
    }

    pub fn draw(&self) {
        let state = self.state.borrow();
        let Some(state) = state.as_ref() else {
            return;
        };
        let calendar = Calendar::now(self.core.language());
        let language = calendar.language;
        let shown = Join::get(&self.ui);
        shown.set_title(state.title(language).into());
        shown.set_total(state.total(language).into());
        shown.set_trouble(state.trouble(language).into());
        shown.set_ready(state.can_start());
        shown.set_running(state.is_running());
        shown.set_done(state.progress() as f32);
        shown.set_percent(state.percent(language).into());
        let lines = state.lines(&calendar).into_iter();
        self.rows.replace(lines.map(JoinRow::from).collect());
    }

    // An answer may be about a box closed since.
    fn change(&self, id: u32, change: impl FnOnce(&mut Joining)) {
        if let Some(state) = self.state.borrow_mut().as_mut().filter(|now| now.id == id) {
            change(state);
        }
        self.draw();
    }

    pub fn moved(&self, moved: &JoinProgress) {
        self.change(moved.id, |state| state.moved(moved));
    }

    // None when no box is left to say how it went.
    fn ended(&self, finished: &JoinFinished) -> Option<bool> {
        let mut done = None;
        self.change(finished.id, |state| done = Some(state.ended(finished)));
        done
    }

    fn shift(&self, index: usize, up: bool) -> Option<usize> {
        let to = self.state.borrow_mut().as_mut()?.shift(index, up);
        self.draw();
        to
    }

    fn start(&self) {
        let mut state = self.state.borrow_mut();
        let Some(joining) = state.as_mut().filter(|state| state.can_start()) else {
            return;
        };
        joining.start();
        let (id, paths) = (joining.id, joining.paths());
        drop(state);
        self.draw();
        let core = self.core.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        *self.cancelled.borrow_mut() = cancelled.clone();
        let sources = paths.clone();
        self.worker.act(
            paths.clone(),
            move |_| {
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let started = noted(core.start_join(id, paths.clone()), &paths.join(", "));
                // Given up before the video had a place among the running ones: nothing was there to stop.
                if cancelled.load(Ordering::Relaxed) {
                    core.cancel_export(id);
                }
                started
            },
            move |page, started: Result<(), Localized>| {
                let refused = started.err().map(|error| JoinFinished {
                    id,
                    sources,
                    path: None,
                    error: Some(error),
                });
                let trouble = refused.and_then(|refused| page.gallery().join_ended(&refused));
                page.fail_all(trouble.into_iter().collect());
            },
        );
    }

    fn cancel(&self) {
        let left = self.state.take();
        Join::get(&self.ui).set_open(false);
        if let Some(joining) = left.filter(Joining::is_running) {
            self.cancelled.borrow().store(true, Ordering::Relaxed);
            self.core.cancel_export(joining.id);
        }
    }

    fn connect(self: &Rc<Self>) {
        let shown = Join::get(&self.ui);
        let joining = Rc::downgrade(self);
        on!(shown, joining, on_shift, |joining, index, up| {
            let to = joining.shift(index as usize, up);
            to.map_or(-1, |to| to as i32)
        });
        shown.on_start(handler(self, |joining| joining.start()));
        shown.on_cancel(handler(self, |joining| joining.cancel()));
    }
}

impl GalleryPage {
    // Gives back what no box is left to show.
    pub fn join_ended(self: &Rc<Self>, finished: &JoinFinished) -> Option<Localized> {
        let followed = self.joining.ended(finished);
        if let Some(path) = &finished.path
            && self.shown.get()
        {
            if followed.is_some() {
                self.joining.close();
                let mut state = self.state.borrow_mut();
                state.selection.clear();
                state.focus_on_after_load(path.clone());
            }
            self.notify(Notice::Joined(file_name(path).to_owned()));
            self.load();
        }
        finished.trouble().filter(|_| followed.is_none())
    }
}

impl From<JoinLine> for JoinRow {
    fn from(line: JoinLine) -> Self {
        Self {
            title: line.title.into(),
            detail: line.detail.into(),
            label: line.label.into(),
            up: line.up.into(),
            down: line.down.into(),
            can_rise: line.can_rise,
            can_sink: line.can_sink,
        }
    }
}

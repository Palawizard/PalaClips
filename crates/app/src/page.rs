use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::view::alerts::fixed_in;
use palaclips_app_core::view::destination::{Destination, Navigation, View};
use palaclips_app_core::view::leave_guard::{LeaveChoice, LeaveGuard, LeaveStep, LeaveText};
use palaclips_app_core::view::quality_tabs::QualityTab;
use palaclips_app_core::{AppCore, AppEvent};
use palaclips_engine::events::Localized;
use slint::{Global, PlatformError};

use crate::gallery::GalleryPage;
use crate::status::StatusPage;
use crate::ui::{Gallery, LeaveRequest, MainWindow, Place, RailRow, Shell, Status, Texts};
use crate::worker::Worker;
use crate::{menus, window};

#[derive(Debug)]
enum LeaveAction {
    Open(Destination),
    Close,
}

pub struct Page {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    navigation: RefCell<Navigation>,
    guard: RefCell<LeaveGuard<LeaveAction>>,
    status: Rc<StatusPage>,
    gallery: Rc<GalleryPage>,
}

impl Page {
    pub fn new(core: &Arc<AppCore>) -> Result<Rc<Self>, PlatformError> {
        let worker =
            Worker::start(core).map_err(|error| PlatformError::OtherError(error.into()))?;
        let worker = Rc::new(worker);
        let ui = MainWindow::new()?;
        connect_texts(&ui);
        menus::connect(&ui);
        let page = Rc::new(Self {
            core: core.clone(),
            status: StatusPage::new(&ui, core, &worker),
            gallery: GalleryPage::new(&ui, core, &worker),
            worker,
            navigation: RefCell::default(),
            guard: RefCell::default(),
            ui,
        });
        page.connect_links();
        page.connect_shell();
        page.refresh();
        Ok(page)
    }

    pub fn ui(&self) -> &MainWindow {
        &self.ui
    }

    pub fn core(&self) -> &Arc<AppCore> {
        &self.core
    }

    pub fn status(&self) -> &Rc<StatusPage> {
        &self.status
    }

    pub fn gallery(&self) -> &Rc<GalleryPage> {
        &self.gallery
    }

    pub fn may_close(&self) -> bool {
        let leave = self.guard.borrow_mut().leave(LeaveAction::Close);
        self.show_leave_request();
        leave.is_some()
    }

    pub fn receive(&self, event: AppEvent) {
        match event {
            AppEvent::Engine(event) => self.status.receive(&event),
            AppEvent::ConfigChanged(_) | AppEvent::HotkeysChanged => self.refresh(),
            AppEvent::LibraryChanged(change) => {
                self.gallery.library_changed(change.clone());
                self.status.library_changed(change);
            }
            AppEvent::CompressChanged(_)
            | AppEvent::ExportProgress { .. }
            | AppEvent::ExportFinished { .. } => {}
        }
    }

    fn refresh(&self) {
        Texts::get(&self.ui).set_language(language_index(self.core.language()));
        self.status.refresh();
        self.gallery.refresh();
    }

    fn open(&self, destination: Destination) {
        let leaves = self.navigation.borrow().leaves_page(&destination);
        let action = LeaveAction::Open(destination);
        let allowed = if leaves {
            self.guard.borrow_mut().leave(action)
        } else {
            Some(action)
        };
        self.show_leave_request();
        if let Some(action) = allowed {
            self.follow(action);
        }
    }

    fn follow(&self, action: LeaveAction) {
        match action {
            LeaveAction::Close => {
                crate::app::on_main_thread(window::close);
            }
            LeaveAction::Open(destination) => {
                self.navigation.borrow_mut().open(&destination);
                let view = self.navigation.borrow().view();
                if view == View::Status {
                    self.status.show();
                } else {
                    self.status.hide();
                }
                self.show_view(view);
                if view == View::Gallery {
                    self.gallery.show();
                } else {
                    self.gallery.hide();
                }
            }
        }
    }

    fn show_view(&self, view: View) {
        let shell = Shell::get(&self.ui);
        shell.set_view_name(view.name_key().into());
        shell.set_view(place_of(view));
    }

    fn choose(&self, choice: LeaveChoice) {
        let step = self.guard.borrow_mut().choose(choice);
        let action = match step {
            LeaveStep::Wait => None,
            LeaveStep::Apply(_) => self.guard.borrow_mut().applied(false),
            LeaveStep::Discard { then, .. } => Some(then),
        };
        self.show_leave_request();
        if let Some(action) = action {
            self.follow(action);
        }
    }

    fn show_leave_request(&self) {
        let asked = self.guard.borrow().asking();
        let request = asked.map(|changes| LeaveText::new(self.core.language(), &changes));
        Shell::get(&self.ui).set_leave(request.map(LeaveRequest::from).unwrap_or_default());
    }

    fn open_clip(self: &Rc<Self>, path: String) {
        self.status.notify(None);
        self.worker.run(
            move |core| core.get_clip(&path).map(|_| path),
            |found| {
                window::with_page(|page| page.clip_found(found));
            },
        );
    }

    fn clip_found(&self, found: Result<String, Localized>) {
        match found {
            Ok(path) => self.open(Destination::clip(&path)),
            Err(error) if self.navigation.borrow().view() == View::Gallery => {
                self.gallery.fail(error);
            }
            Err(error) => self.status.notify(Some(error)),
        }
    }

    fn connect_links(self: &Rc<Self>) {
        let status = Status::get(&self.ui);
        let opens =
            |destination: fn() -> Destination| self.handler(move |page| page.open(destination()));
        status.on_open_replay_quality(opens(|| Destination::quality(QualityTab::Replay)));
        status.on_open_recording_quality(opens(|| Destination::quality(QualityTab::Recording)));
        status.on_open_source(opens(|| Destination::page(View::Capture)));
        status.on_open_audio(opens(|| Destination::page(View::Audio)));
        let page = Rc::downgrade(self);
        status.on_open_fix(move |code| {
            with(&page, |page| {
                if let Some(destination) = fixed_in(&code) {
                    page.open(destination);
                }
            });
        });
        let page = Rc::downgrade(self);
        status.on_open_clip(move |path| with(&page, |page| page.open_clip(path.into())));
        let gallery = Gallery::get(&self.ui);
        let page = Rc::downgrade(self);
        gallery.on_open(move |path| with(&page, |page| page.open_clip(path.into())));
        gallery.on_compress(opens(|| Destination::page(View::Compress)));
    }

    fn connect_shell(self: &Rc<Self>) {
        let shell = Shell::get(&self.ui);
        let rows = View::ALL.map(|view| RailRow {
            place: place_of(view),
            name: view.name_key().into(),
        });
        shell.set_views(rows.as_slice().into());
        self.show_view(self.navigation.borrow().view());
        let page = Rc::downgrade(self);
        shell.on_open_view(move |place| {
            with(&page, |page| page.open(Destination::page(view_of(place))));
        });
        shell.on_stay(self.handler(|page| page.choose(LeaveChoice::Stay)));
        shell.on_discard(self.handler(|page| page.choose(LeaveChoice::Discard)));
        shell.on_apply(self.handler(|page| page.choose(LeaveChoice::Apply)));
    }

    fn handler(self: &Rc<Self>, action: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let page = Rc::downgrade(self);
        move || with(&page, &action)
    }
}

impl From<LeaveText> for LeaveRequest {
    fn from(text: LeaveText) -> Self {
        Self {
            open: true,
            pages: text.pages.into(),
            warning: text.warning.into(),
            apply: text.apply.into(),
            restarts: text.restarts,
            applying: false,
        }
    }
}

fn place_of(view: View) -> Place {
    match view {
        View::Status => Place::Status,
        View::Gallery => Place::Gallery,
        View::Capture => Place::Capture,
        View::Audio => Place::Audio,
        View::Compress => Place::Compress,
        View::Settings => Place::Settings,
    }
}

fn view_of(place: Place) -> View {
    match place {
        Place::Status => View::Status,
        Place::Gallery => View::Gallery,
        Place::Capture => View::Capture,
        Place::Audio => View::Audio,
        Place::Compress => View::Compress,
        Place::Settings => View::Settings,
    }
}

fn with(page: &Weak<Page>, action: impl FnOnce(&Rc<Page>)) {
    if let Some(page) = page.upgrade() {
        action(&page);
    }
}

fn connect_texts(ui: &MainWindow) {
    Texts::get(ui).on_find(|key, language| {
        let language = if language == language_index(Language::En) {
            Language::En
        } else {
            Language::Fr
        };
        i18n::text(language, &key).into()
    });
}

fn language_index(language: Language) -> i32 {
    match language {
        Language::Fr => 0,
        Language::En => 1,
    }
}

#[cfg(test)]
mod tests;

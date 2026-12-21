use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::i18n::{self, Language};
use palaclips_app_core::view::alerts::fixed_in;
use palaclips_app_core::view::config_draft::Save;
use palaclips_app_core::view::destination::{Destination, Navigation, View, player_exit};
use palaclips_app_core::view::failures::{FailurePlace, Front, failure_place};
use palaclips_app_core::view::labels::clip_hint_key;
use palaclips_app_core::view::leave_guard::{LeaveChoice, LeaveGuard, LeaveStep, LeaveText};
use palaclips_app_core::view::quality_tabs::QualityTab;
use palaclips_app_core::{AppCore, AppEvent};
use palaclips_engine::EngineConfig;
use palaclips_engine::events::{EngineEvent, Localized};
use slint::{Global, PlatformError};

use crate::app_icons::AppIcons;
use crate::capture::CapturePage;
use crate::draft::{Owner, PageDraft};
use crate::gallery::{GalleryPage, Notice};
use crate::icons::Pixels;
use crate::meters::LevelMeters;
use crate::player::{ClipToPlay, PlayerPage};
use crate::status::StatusPage;
use crate::ui::{
    Capture, Gallery, LeaveRequest, MainWindow, Place, Player, RailRow, Shell, Status, Texts,
};
use crate::wiring::{handler, with};
use crate::worker::{Worker, noted};
use crate::{menus, window};

#[derive(Debug)]
enum LeaveAction {
    Open(Destination),
    Play(Box<ClipToPlay>),
    Close,
}

pub struct Page {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    meters: Rc<LevelMeters>,
    icons: Rc<AppIcons>,
    navigation: RefCell<Navigation>,
    guard: RefCell<LeaveGuard<LeaveAction>>,
    status: Rc<StatusPage>,
    gallery: Rc<GalleryPage>,
    player: Rc<PlayerPage>,
    capture: Rc<CapturePage>,
    // How many pages still have to answer before the window leaves, and whether all did well so far.
    applying: Cell<Option<(usize, bool)>>,
    exit: Cell<View>,
    // The last clip asked for: an answer to an older question is not played.
    asked: Cell<u64>,
}

impl Page {
    pub fn new(core: &Arc<AppCore>) -> Result<Rc<Self>, PlatformError> {
        let worker =
            Worker::start(core).map_err(|error| PlatformError::OtherError(error.into()))?;
        let worker = Rc::new(worker);
        let ui = MainWindow::new()?;
        connect_texts(&ui);
        menus::connect(&ui);
        let meters = LevelMeters::new(&ui, core);
        let icons = AppIcons::new(&worker);
        let page = Rc::new(Self {
            core: core.clone(),
            status: StatusPage::new(&ui, core, &worker, &meters),
            gallery: GalleryPage::new(&ui, core, &worker),
            player: PlayerPage::new(&ui, core, &worker),
            capture: CapturePage::new(&ui, core, &worker, &icons),
            applying: Cell::default(),
            exit: Cell::new(View::Gallery),
            asked: Cell::default(),
            meters,
            icons,
            worker,
            navigation: RefCell::default(),
            guard: RefCell::default(),
            ui,
        });
        page.connect_links();
        page.connect_player();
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

    pub fn worker(&self) -> Rc<Worker> {
        self.worker.clone()
    }

    pub fn meters(&self) -> &Rc<LevelMeters> {
        &self.meters
    }

    pub fn status(&self) -> &Rc<StatusPage> {
        &self.status
    }

    pub fn gallery(&self) -> &Rc<GalleryPage> {
        &self.gallery
    }

    pub fn player(&self) -> &Rc<PlayerPage> {
        &self.player
    }

    pub fn capture(&self) -> &Rc<CapturePage> {
        &self.capture
    }

    fn draft_of(&self, owner: Owner) -> Option<&PageDraft> {
        match owner {
            Owner::Capture => Some(self.capture.draft()),
            Owner::Audio => None,
        }
    }

    pub fn draft_changed(&self, owner: Owner) {
        let Some(draft) = self.draft_of(owner) else {
            return;
        };
        match draft.pending() {
            Some(change) => self.guard.borrow_mut().set(owner.id(), change),
            None => self.guard.borrow_mut().clear(owner.id()),
        }
        self.capture.refresh();
    }

    pub fn config_saved(&self, owner: Owner, save: &Save, answer: Result<EngineConfig, Localized>) {
        let Some(draft) = self.draft_of(owner) else {
            return;
        };
        let succeeded = draft.answered(save, answer);
        let Some((left, well)) = self.applying.get() else {
            return;
        };
        let well = well && succeeded;
        if left > 1 {
            return self.applying.set(Some((left - 1, well)));
        }
        self.applying.set(None);
        let action = self.guard.borrow_mut().applied(well);
        self.show_leave_request();
        if let Some(action) = action {
            self.follow(action);
        }
    }

    pub fn may_close(&self) -> bool {
        let leave = self.guard.borrow_mut().leave(LeaveAction::Close);
        self.show_leave_request();
        leave.is_some()
    }

    pub fn receive(&self, event: AppEvent) {
        match event {
            AppEvent::Engine(event) => {
                if let EngineEvent::StateChanged { state } = &event {
                    self.capture.engine_state(*state);
                }
                self.meters.receive(&event);
                self.status.receive(&event);
            }
            AppEvent::ConfigChanged(_) | AppEvent::HotkeysChanged => self.refresh(),
            AppEvent::LibraryChanged(change) => {
                if self.player.shows(&change.removed) {
                    self.clip_gone();
                }
                self.gallery.library_changed(change.clone());
                self.status.library_changed(change);
            }
            AppEvent::ExportProgress(progress) => self.player.export_moved(&progress),
            AppEvent::ExportFinished(finished) => {
                self.fail_all(self.player.export_finished(finished));
            }
            AppEvent::CompressChanged(_) => {}
        }
    }

    pub fn icon_read(&self, exe: String, icon: Option<Pixels>) {
        self.icons.read(exe, icon);
        self.capture.refresh();
    }

    fn refresh(&self) {
        Texts::get(&self.ui).set_language(language_index(self.core.language()));
        let plays = self.core.player().play_on_click;
        let shell = Shell::get(&self.ui);
        shell.set_play_on_click(plays);
        shell.set_clip_hint(i18n::text(self.core.language(), clip_hint_key(plays)).into());
        self.status.refresh();
        self.capture.refresh();
        self.gallery.refresh();
        self.player.refresh();
    }

    fn open(&self, destination: Destination) {
        let leaves = self.navigation.borrow().leaves_page(&destination);
        self.leave(leaves, LeaveAction::Open(destination));
    }

    fn leave(&self, leaves: bool, action: LeaveAction) {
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
            LeaveAction::Play(found) => self.play(*found),
            LeaveAction::Open(destination) => {
                self.next_asked();
                self.player.close();
                self.navigation.borrow_mut().open(&destination);
                let view = self.navigation.borrow().view();
                self.show_only(Some(view));
                self.show_view(view);
            }
        }
    }

    fn play(&self, found: ClipToPlay) {
        let from = self.navigation.borrow().view();
        let destination = Destination::clip(&found.clip.path);
        self.navigation.borrow_mut().open(&destination);
        self.exit.set(if from == View::Gallery {
            View::Gallery
        } else {
            player_exit(self.navigation.borrow().request())
        });
        self.show_only(None);
        self.player.open(found);
        self.show_view(View::Gallery);
    }

    fn show_only(&self, view: Option<View>) {
        match view {
            Some(View::Status) => self.status.show(),
            _ => self.status.hide(),
        }
        match view {
            Some(View::Gallery) => self.gallery.show(),
            _ => self.gallery.hide(),
        }
        match view {
            Some(View::Capture) => self.capture.show(),
            _ => self.capture.hide(),
        }
        self.meters.show(view == Some(View::Status));
    }

    fn leave_player(&self) {
        let exit = self.exit.get();
        if exit != View::Gallery {
            let played = self.player.path();
            self.open(Destination::page(exit));
            if let Some(path) = played {
                self.status.focus_clip(&path);
            }
            return;
        }
        if let Some(clip) = self.player.close() {
            self.gallery.show_on(clip.path);
        }
    }

    fn trash_played(&self) {
        if let Some(clip) = self.player.close() {
            self.gallery.show();
            self.gallery.trash_played(&clip);
        }
    }

    fn clip_gone(&self) {
        if let Some(clip) = self.player.discard() {
            self.gallery.show();
            self.gallery.notify(Notice::Gone(Box::new(clip)));
        }
    }

    // A page shows one message at a time: the others wait on the status page.
    pub fn fail_all(&self, errors: Vec<Localized>) {
        let mut errors = errors.into_iter();
        if let Some(first) = errors.next() {
            self.fail(first);
        }
        errors.for_each(|error| self.core.keep_failure(error));
    }

    fn fail(&self, error: Localized) {
        let front = Front {
            view: self.navigation.borrow().view(),
            player_open: self.player.is_open(),
        };
        match failure_place(Some(front)) {
            FailurePlace::Player => self.player.tell(error),
            FailurePlace::Page(View::Gallery) => self.gallery.tell(error),
            FailurePlace::StatusNotice => {
                self.status.notify(Some(error.clone()));
                self.core.keep_failure(error);
            }
            FailurePlace::Page(_) | FailurePlace::Kept | FailurePlace::Announced => {
                self.core.keep_failure(error);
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
            LeaveStep::Apply(pages) => self.apply_before_leaving(&pages),
            LeaveStep::Discard { pages, then } => {
                let drafts = pages.iter().filter_map(|id| Owner::of(id));
                drafts
                    .filter_map(|owner| self.draft_of(owner))
                    .for_each(PageDraft::cancel);
                Some(then)
            }
        };
        self.show_leave_request();
        if let Some(action) = action {
            self.follow(action);
        }
    }

    // The answers come later: the dialog waits for them with its buttons off.
    fn apply_before_leaving(&self, pages: &[&'static str]) -> Option<LeaveAction> {
        let drafts = pages.iter().filter_map(|id| Owner::of(id));
        let sent = drafts
            .filter_map(|owner| self.draft_of(owner))
            .filter(|draft| draft.apply())
            .count();
        if sent == 0 {
            return self.guard.borrow_mut().applied(true);
        }
        self.applying.set(Some((sent, true)));
        None
    }

    fn show_leave_request(&self) {
        let asked = self.guard.borrow().asking();
        let request = asked.map(|changes| LeaveText::new(self.core.language(), &changes));
        let mut request = request.map(LeaveRequest::from).unwrap_or_default();
        request.applying = self.applying.get().is_some();
        Shell::get(&self.ui).set_leave(request);
    }

    fn open_clip(self: &Rc<Self>, path: String) {
        self.status.notify(None);
        let plays = self.core.player().play_on_click;
        let asked = self.next_asked();
        self.worker.run(
            move |core| noted(ClipToPlay::read(core, &path, plays), &path),
            move |found| window::with_page(|page| page.clip_answered(asked, found)),
        );
    }

    pub(crate) fn next_asked(&self) -> u64 {
        self.asked.set(self.asked.get() + 1);
        self.asked.get()
    }

    pub(crate) fn clip_answered(&self, asked: u64, found: Result<ClipToPlay, Localized>) {
        if asked == self.asked.get() {
            self.clip_found(found);
        }
    }

    pub(crate) fn clip_found(&self, found: Result<ClipToPlay, Localized>) {
        match found {
            // Asked twice, by a double click where one is enough.
            Ok(found) if self.player.shows(std::slice::from_ref(&found.clip.path)) => {}
            Ok(found) => {
                let destination = Destination::clip(&found.clip.path);
                let leaves = self.navigation.borrow().leaves_page(&destination);
                self.leave(leaves, LeaveAction::Play(Box::new(found)));
            }
            Err(error) => self.fail(error),
        }
    }

    fn connect_player(self: &Rc<Self>) {
        let player = Player::get(&self.ui);
        player.on_back(handler(self, |page| page.leave_player()));
        player.on_trash(handler(self, |page| page.trash_played()));
        player.on_compress(handler(self, |page| {
            page.open(Destination::page(View::Compress))
        }));
    }

    fn connect_links(self: &Rc<Self>) {
        let status = Status::get(&self.ui);
        let opens =
            |destination: fn() -> Destination| handler(self, move |page| page.open(destination()));
        status.on_open_replay_quality(opens(|| Destination::quality(QualityTab::Replay)));
        status.on_open_recording_quality(opens(|| Destination::quality(QualityTab::Recording)));
        status.on_open_source(opens(|| Destination::page(View::Capture)));
        status.on_open_audio(opens(|| Destination::page(View::Audio)));
        Capture::get(&self.ui).on_open_quality(opens(|| Destination::quality(QualityTab::Replay)));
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
        shell.on_stay(handler(self, |page| page.choose(LeaveChoice::Stay)));
        shell.on_discard(handler(self, |page| page.choose(LeaveChoice::Discard)));
        shell.on_apply(handler(self, |page| page.choose(LeaveChoice::Apply)));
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

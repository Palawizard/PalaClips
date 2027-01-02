use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::actions::about_clips;
use palaclips_app_core::i18n;
use palaclips_app_core::notice::Sight;
use palaclips_app_core::view::alerts::fixed_in;
use palaclips_app_core::view::compress::target;
use palaclips_app_core::view::config_draft::Save;
use palaclips_app_core::view::destination::{Destination, View};
use palaclips_app_core::view::failures::{FailurePlace, Front, failure_place};
use palaclips_app_core::view::labels::clip_hint_key;
use palaclips_app_core::view::leave_guard::LeaveChoice;
use palaclips_app_core::view::navigation::Navigation;
use palaclips_app_core::view::quality_tabs::QualityTab;
use palaclips_app_core::{AppCore, AppEvent};
use palaclips_engine::EngineConfig;
use palaclips_engine::calibrate::Calibration;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::{EngineEvent, EngineState, Localized};
use slint::{Global, PlatformError};

use self::leaving::Leaving;
pub use self::leaving::end_typing;
use self::part::Part;
use crate::app_icons::AppIcons;
use crate::audio::AudioPage;
use crate::capture::CapturePage;
use crate::compress::CompressPage;
use crate::discord::DiscordLine;
use crate::draft::{Owner, PageDraft};
use crate::gallery::GalleryPage;
use crate::icons::Pixels;
use crate::meters::LevelMeters;
use crate::onboarding::OnboardingPage;
use crate::pictures::{Batch, Pictures};
use crate::player::PlayerPage;
use crate::settings::{SettingsPage, section_of};
use crate::status::StatusPage;
use crate::ui::{
    Capture, Footer, Gallery, MainWindow, Place, Player, QuitRequest, RailRow, Settings, Shell,
    Status,
};
use crate::wiring::{handler, with};
use crate::worker::Worker;
use crate::{app, fonts, menus, texts, window};

mod beside;
mod leaving;
mod moves;
mod part;
mod rail;
#[cfg(test)]
mod tests;

pub struct Page {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    meters: Rc<LevelMeters>,
    icons: Rc<AppIcons>,
    pictures: Rc<Pictures>,
    navigation: RefCell<Navigation>,
    leaving: Leaving,
    status: Rc<StatusPage>,
    gallery: Rc<GalleryPage>,
    player: Rc<PlayerPage>,
    capture: Rc<CapturePage>,
    audio: Rc<AudioPage>,
    compress: Rc<CompressPage>,
    discord: Rc<DiscordLine>,
    settings: Rc<SettingsPage>,
    onboarding: Rc<OnboardingPage>,
    // The last clip asked for: an answer to an older question is not played.
    asked: Cell<u64>,
}

impl Page {
    pub fn new(core: &Arc<AppCore>) -> Result<Rc<Self>, PlatformError> {
        let start = || Worker::start(core).map_err(|error| PlatformError::OtherError(error.into()));
        let worker = Rc::new(start()?);
        let ui = MainWindow::new()?;
        fonts::show_chinese();
        texts::connect(&ui);
        menus::connect(&ui);
        let meters = LevelMeters::new(&ui, core);
        let icons = AppIcons::new(&worker);
        let pictures = Pictures::new(&worker);
        let capture = CapturePage::new(&ui, core, &worker, &icons);
        let settings = SettingsPage::new(&ui, core, &worker, &icons);
        let asked_first = (&capture, &settings);
        let page = Rc::new(Self {
            core: core.clone(),
            onboarding: OnboardingPage::new(&ui, core, &worker, &pictures, asked_first),
            status: StatusPage::new(&ui, core, &worker, &meters, &pictures),
            gallery: GalleryPage::new(&ui, core, &worker, &pictures),
            player: PlayerPage::new(&ui, core, &worker),
            capture,
            audio: AudioPage::new(&ui, core, &worker, start()?, &icons, &meters),
            compress: CompressPage::new(&ui, core, &worker, start()?, &pictures),
            discord: DiscordLine::new(&ui, core, &worker),
            settings,
            asked: Cell::default(),
            meters,
            icons,
            pictures,
            worker,
            navigation: RefCell::default(),
            leaving: Leaving::default(),
            ui,
        });
        page.connect_links();
        page.connect_player();
        page.connect_shell();
        if page.onboarding.is_open() {
            page.show_only(None);
        }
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

    pub fn audio(&self) -> &Rc<AudioPage> {
        &self.audio
    }

    pub fn compress(&self) -> &Rc<CompressPage> {
        &self.compress
    }

    pub fn settings(&self) -> &Rc<SettingsPage> {
        &self.settings
    }

    pub fn onboarding(&self) -> &Rc<OnboardingPage> {
        &self.onboarding
    }

    fn draft_of(&self, owner: Owner) -> &PageDraft {
        match owner {
            Owner::Capture => self.capture.draft(),
            Owner::Audio => self.audio.draft(),
            Owner::Settings(_) => self.settings.draft(),
            Owner::Onboarding => self.onboarding.draft(),
        }
    }

    fn parts(&self) -> [&dyn Part; 6] {
        [
            &self.status,
            &self.gallery,
            &self.capture,
            &self.audio,
            &self.compress,
            &self.settings,
        ]
    }

    fn drafts(&self) -> [&PageDraft; 4] {
        [
            self.capture.draft(),
            self.audio.draft(),
            self.settings.draft(),
            self.onboarding.draft(),
        ]
    }

    pub fn is_in_front(&self, owner: Owner) -> bool {
        self.draft_in_front() == Some(owner)
    }

    fn draft_in_front(&self) -> Option<Owner> {
        if self.onboarding.is_open() {
            return Some(Owner::Onboarding);
        }
        let navigation = self.navigation.borrow();
        match navigation.view() {
            View::Capture => Some(Owner::Capture),
            View::Audio => Some(Owner::Audio),
            View::Settings => Some(Owner::Settings(navigation.section())),
            View::Status | View::Gallery | View::Compress => None,
        }
    }

    // A page that was left cannot say why its change was refused: the one in its place does.
    pub fn fail_from(&self, from: Owner, error: Localized) {
        match self.draft_in_front() {
            Some(owner) => self.draft_of(owner).fail(Some(from), error),
            None => self.fail(error),
        }
    }

    // The first launch shows parts of other pages, and says in their place why they were refused.
    pub fn went_well(&self, from: Owner) {
        if self.onboarding.is_open() {
            self.onboarding.draft().over(from);
        }
    }

    pub fn config_saved(&self, owner: Owner, save: &Save, answer: Result<EngineConfig, Localized>) {
        let answer = self.draft_of(owner).answered(save, answer);
        let well = answer.is_ok();
        if let Err(error) = answer {
            self.fail_from(owner, error);
        } else {
            self.went_well(owner);
        }
        if owner == Owner::Audio {
            self.audio.saved(save.number, well);
        }
        if owner == Owner::Onboarding {
            self.onboarding.saved(save.number, well);
        }
        self.saved_before_leaving((owner, save.number), well);
    }

    pub fn calibrated(&self, answer: Result<Calibration, Localized>) {
        if let Err(error) = &answer
            && !self.is_in_front(Owner::Audio)
        {
            self.fail_from(Owner::Audio, error.clone());
        }
        self.audio.calibrated(answer);
    }

    pub fn receive(&self, event: AppEvent) {
        match event {
            AppEvent::Engine(event) => {
                if let EngineEvent::StateChanged { state } = &event {
                    self.engine_state(*state);
                }
                if let EngineEvent::StateChanged { .. }
                | EngineEvent::Alert { .. }
                | EngineEvent::AlertCleared { .. } = &event
                {
                    self.show_state();
                }
                self.meters.receive(&event);
                self.parts().iter().for_each(|part| part.receive(&event));
                self.onboarding.receive(&event);
            }
            AppEvent::ConfigChanged(_) | AppEvent::HotkeysChanged => self.refresh(),
            AppEvent::LibraryChanged(change) => {
                self.forget(&change.removed);
                if self.player.shows(&change.removed) {
                    self.clip_gone();
                }
                self.compress.library_changed(&change);
                self.gallery.library_changed(change.clone());
                self.status.library_changed(change);
                self.onboarding.trial().library_changed();
            }
            AppEvent::ExportProgress(progress) => self.player.export_moved(&progress),
            AppEvent::ExportReplaces(path) => self.player.release(&path),
            AppEvent::ExportFinished(finished) => {
                if finished.replaced {
                    self.compress.clip_replaced(&finished.source);
                }
                self.fail_all(self.player.export_finished(finished));
            }
            AppEvent::JoinProgress(moved) => self.gallery.joining().moved(&moved),
            AppEvent::JoinFinished(finished) => {
                self.fail_all(self.gallery.join_ended(&finished).into_iter().collect());
                if !self.gallery.is_shown() {
                    self.core.join_ready(&finished, window::sight(self));
                }
            }
            AppEvent::CompressChanged(job) => {
                let sight = window::sight(self);
                let in_sight = sight == Sight::Front && self.shows_the_discord_line();
                let followed = self.player.compression_moved(&job)
                    || self.discord.compression_moved(&job, in_sight);
                let troubles = self.compress.job_changed(&job);
                if !followed {
                    self.fail_all(troubles);
                    let told = in_sight && self.core.discord_copy().shows(&job);
                    if !told {
                        self.core.copy_ready(&job, sight);
                    }
                }
            }
        }
        self.refresh_quit_question();
    }

    pub fn catch_up(&self) {
        self.engine_state(self.core.state());
        self.show_state();
        self.discord.catch_up();
        self.refresh_quit_question();
    }

    fn engine_state(&self, state: EngineState) {
        let drafts = self.drafts();
        drafts.iter().for_each(|draft| draft.engine_state(state));
    }

    pub fn set_rate(&self, rate: LevelRate) {
        self.parts().iter().for_each(|part| part.set_rate(rate));
        if rate == LevelRate::Focused {
            self.onboarding.look_again();
        }
    }

    pub fn icon_read(&self, exe: String, icon: Option<Pixels>) {
        self.icons.read(exe, icon);
        self.capture.refresh();
        self.audio.refresh();
        self.settings.refresh();
    }

    pub fn pictures_read(&self, read: Batch) {
        self.pictures.read(read);
        self.status.refresh();
        self.gallery.pictures_read();
        self.compress.pictures_read();
        self.onboarding.trial().draw();
    }

    pub fn refresh(&self) {
        texts::set_language(&self.ui, self.core.language());
        let plays = self.core.player().play_on_click;
        let shell = Shell::get(&self.ui);
        shell.set_play_on_click(plays);
        self.show_state();
        shell.set_clip_hint(i18n::text(self.core.language(), clip_hint_key(plays)).into());
        self.parts().iter().for_each(|part| part.refresh());
        self.player.refresh();
        self.discord.draw();
        self.show_target();
        self.onboarding.refresh();
    }

    // A page shows one message at a time: the others wait on the status page.
    pub fn fail_all(&self, errors: Vec<Localized>) {
        let mut errors = errors.into_iter();
        if let Some(first) = errors.next() {
            self.fail(first);
        }
        errors.for_each(|error| self.core.keep_failure(error));
    }

    // For an answer that may come once the user is elsewhere.
    pub fn fail_about(&self, clip: String, error: &Localized) {
        let error = about_clips(&[clip], error);
        if window::sight(self) != Sight::Front {
            self.core.tell_without_a_window(&[], &error);
        }
        self.fail(error);
    }

    pub fn fail(&self, error: Localized) {
        if self.onboarding.is_open() {
            self.onboarding.draft().fail(None, error.clone());
            self.core.keep_failure(error);
            return;
        }
        let front = Front {
            view: self.navigation.borrow().view(),
            player_open: self.player.is_open(),
        };
        match failure_place(front) {
            FailurePlace::Player => self.player.tell(error),
            FailurePlace::Page(View::Gallery) => self.gallery.tell(error),
            FailurePlace::Page(View::Compress) => self.compress.tell(error),
            FailurePlace::StatusNotice => {
                self.status.notify(Some(error.clone()));
                self.core.keep_failure(error);
            }
            FailurePlace::Page(_) | FailurePlace::Footer => {
                if let Some(owner) = self.draft_in_front() {
                    self.draft_of(owner).fail(None, error.clone());
                }
                self.core.keep_failure(error);
            }
        }
    }

    fn connect_player(self: &Rc<Self>) {
        let player = Player::get(&self.ui);
        player.on_back(handler(self, |page| page.leave_player()));
        player.on_trash(handler(self, |page| page.trash_played()));
        let page = Rc::downgrade(self);
        player.on_open_beside(move |step| with(&page, |page| page.open_beside(step)));
        player.on_compress(handler(self, |page| {
            page.compress_videos(page.player.to_compress().into_iter().collect());
        }));
        let page = Rc::downgrade(self);
        player.on_share(move |copies| {
            with(&page, |page| {
                page.player.share(&page.compress.options(), copies)
            });
        });
    }

    fn show_target(&self) {
        let size = target(self.core.language(), self.compress.options().target_bytes());
        Player::get(&self.ui).set_compress_target(size.into());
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
        status.on_open_gallery(opens(|| Destination::page(View::Gallery)));
        let page = Rc::downgrade(self);
        status.on_choose(move |item| with(&page, |page| page.choose_recent(item as usize)));
        let gallery = Gallery::get(&self.ui);
        let page = Rc::downgrade(self);
        gallery.on_open(move |path| with(&page, |page| page.open_clip(path.into())));
        let page = Rc::downgrade(self);
        Settings::get(&self.ui).on_open_section(move |part| {
            with(&page, |page| {
                page.open(Destination::settings(section_of(part)));
            });
        });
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
        shell.on_stay_open(handler(self, |page| {
            Shell::get(&page.ui).set_quit_asked(QuitRequest::default());
        }));
        shell.on_quit(app::quit);
        let footer = Footer::get(&self.ui);
        footer.on_apply(handler(self, |page| page.end_draft(true)));
        footer.on_discard(handler(self, |page| page.end_draft(false)));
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

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use palaclips_app_core::settings::AtCutEnd;
use palaclips_app_core::view::alerts::NOTICE;
use palaclips_app_core::view::choices::named;
use palaclips_app_core::view::cut::CUT_ENDS;
use palaclips_app_core::view::drafts::DraftRequest;
use palaclips_app_core::view::extract::{mode_key, sound_key};
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::menu::player_shortcuts;
use palaclips_app_core::view::mix::Loudness;
use palaclips_app_core::view::sharing::Sharing;
use palaclips_app_core::view::zoom::Zoom;
use palaclips_app_core::{AppCore, settings};
use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;
use slint::{ComponentHandle, Global, Timer, TimerMode};

use crate::menus::{self, Choices};
use crate::rows::Rows;
use crate::ui::{MainWindow, MenuRow, Player as Shown, PlayerTrack};
use crate::window;
use crate::wiring::{after, handler, with};
use crate::worker::{Worker, noted};

mod extract;
mod keys;
mod media;
mod origin;
mod playback;
mod reading;
mod scene;
mod sharing;
mod stage;
mod state;
mod surface;
mod volume;
mod waves;
mod zoom;

use reading::Reading;
use scene::Scene;
use stage::end;
pub use state::ClipToPlay;
use state::{CopyOf, Opened, Wave, keep_error};
use surface::{Area, Surface};

const LAST_WAIT: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Models {
    tracks: Rows<PlayerTrack>,
    shortcuts: Rows<MenuRow>,
    precise: Choices<bool>,
    mixed: Choices<bool>,
    cut_ends: Choices<AtCutEnd>,
}

#[derive(Default)]
struct Timers {
    time: Timer,
    mix: Timer,
    volume: Timer,
    notice: Timer,
    export: Timer,
    drawing: Timer,
}

pub struct PlayerPage {
    itself: Weak<Self>,
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    reading: RefCell<Option<Reading>>,
    wave_width: Cell<f32>,
    loudness: Cell<Loudness>,
    opened: RefCell<Option<Opened>>,
    sharing: RefCell<Sharing>,
    closing: RefCell<Vec<(u64, Surface)>>,
    ends: Cell<u64>,
    area: Cell<Area>,
    covers: Cell<[Area; 4]>,
    models: Models,
    timers: Timers,
}

impl PlayerPage {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>, worker: &Rc<Worker>) -> Rc<Self> {
        let page = Rc::new_cyclic(|itself| Self {
            itself: itself.clone(),
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            reading: RefCell::default(),
            wave_width: Cell::default(),
            loudness: Cell::new(Loudness::kept(core.player().volume)),
            opened: RefCell::default(),
            sharing: RefCell::default(),
            closing: RefCell::default(),
            ends: Cell::default(),
            area: Cell::default(),
            covers: Cell::default(),
            models: Models::default(),
            timers: Timers::default(),
        });
        page.connect_models();
        page.connect_stage();
        page.connect_playback();
        page.connect_extract();
        page.connect_actions();
        page
    }

    pub fn open(&self, found: ClipToPlay) {
        self.set_fullscreen(false);
        self.go_on_with(found);
    }

    // Another clip on the same page, in full screen or not.
    pub fn go_on_with(&self, found: ClipToPlay) {
        Shown::get(&self.ui).set_options_open(false);
        self.sharing.take();
        self.replace(found, |_| {});
    }

    // Takes the place of the clip on the page, which stays as it is around it.
    fn replace(&self, found: ClipToPlay, prepare: impl FnOnce(&mut Opened)) {
        self.save_mix();
        self.save_volume();
        let area = self.area.get();
        let replaces = self.put_away().is_some();
        let mut opened = Opened::new(found, &self.core.config().audio, self.core.language());
        prepare(&mut opened);
        let shown = Shown::get(&self.ui);
        shown.set_extract_name(opened.extract.name.as_str().into());
        let player = self.core.player();
        shown.set_tracks_folded(player.tracks_folded);
        shown.set_tracks_height(player.tracks_height.map_or(-1, |height| height as i32));
        self.opened.replace(Some(opened));
        self.refresh();
        shown.set_open(true);
        if replaces {
            // The page stays the same and does not say again where the video goes.
            self.area.set(area);
            self.place();
        }
        self.read_waves();
    }

    pub fn close(&self) -> Option<Clip> {
        self.save_mix();
        self.save_volume();
        self.discard()
    }

    // For a clip that is gone: there is nothing left to save its mix on.
    pub fn discard(&self) -> Option<Clip> {
        let clip = self.put_away()?;
        self.sharing.take();
        self.set_fullscreen(false);
        Shown::get(&self.ui).set_open(false);
        Some(clip)
    }

    fn put_away(&self) -> Option<Clip> {
        self.timers.mix.stop();
        self.forget_the_question();
        let mut opened = self.opened.take()?;
        self.reading.take();
        self.area.take();
        self.timers.time.stop();
        self.let_go(opened.media.stop(), opened.surface.take());
        Some(opened.clip)
    }

    // The app may stop right after the window, before the worker had time to do it.
    pub fn close_with_the_window(&self) {
        self.save_volume_now();
        let Some(mut opened) = self.opened.take() else {
            return;
        };
        self.reading.take();
        self.timers.time.stop();
        if opened.mix_unsaved {
            let path = &opened.clip.path;
            if let Err(error) = noted(self.core.set_clip_mix(path, opened.mix), path) {
                self.core
                    .tell_without_a_window(std::slice::from_ref(path), &error);
            }
        }
        // A file on a network drive that no longer answers must not hold the whole app.
        let (sender, ended) = channel();
        let ending = end(opened.media.stop(), move || {
            sender.send(()).ok();
        });
        if ending.is_ok() && ended.recv_timeout(LAST_WAIT).is_err() {
            tracing::warn!(
                path = opened.clip.path,
                "player still open after its window"
            );
        }
    }

    pub fn is_open(&self) -> bool {
        self.opened.borrow().is_some()
    }

    pub fn tell(&self, error: Localized) {
        self.change(|opened| opened.error = Some(error));
    }

    pub fn path(&self) -> Option<String> {
        let opened = self.opened.borrow();
        opened.as_ref().map(|opened| opened.clip.path.clone())
    }

    pub fn to_compress(&self) -> Option<DraftRequest> {
        let opened = self.opened.borrow();
        Some(opened.as_ref()?.to_compress(self.core.player()))
    }

    pub fn shows(&self, paths: &[String]) -> bool {
        self.path().is_some_and(|path| paths.contains(&path))
    }

    pub fn refresh(&self) {
        let language = self.core.language();
        let models = &self.models;
        let shortcuts = menus::shortcuts(player_shortcuts(language));
        models.shortcuts.replace(shortcuts);
        let either = [false, true];
        models.precise.offer(named(language, &either, mode_key));
        models.mixed.offer(named(language, &either, sound_key));
        models
            .cut_ends
            .offer(named(language, &CUT_ENDS, AtCutEnd::key));
        self.draw();
    }

    pub fn rescale(&self) {
        self.resize_waves(self.wave_width.get());
        self.place();
    }

    fn draw(&self) {
        let calendar = self.calendar();
        let config = self.core.config();
        let opened = self.opened.borrow();
        let Some(opened) = &*opened else {
            return;
        };
        let sharing = self.sharing.borrow();
        let scene = Scene {
            opened,
            sharing: &sharing,
            calendar: &calendar,
            audio: &config.audio,
            player: self.core.player(),
        };
        let shown = Shown::get(&self.ui);
        scene.show_clip(&shown);
        scene.show_cut(&shown);
        scene.show_extract(&shown);
        scene.show_time(&shown, self.wave_pixels());
        self.show_choices(&shown, opened);
        self.show_loudness(&shown);
        self.models.tracks.replace(scene.tracks());
        self.watch_time(opened);
    }

    fn show_choices(&self, shown: &Shown<'_>, opened: &Opened) {
        let (models, extract) = (&self.models, &opened.extract);
        let at_cut_end = self.core.player().at_cut_end;
        shown.set_at_cut_end(models.cut_ends.place(&at_cut_end));
        shown.set_mode(models.precise.place(&extract.precise));
        shown.set_sound(models.mixed.place(&extract.mixed));
    }

    fn show_time(&self, opened: &Opened) {
        let scene = Scene {
            opened,
            sharing: &self.sharing.borrow(),
            calendar: &self.calendar(),
            audio: &self.core.config().audio,
            player: self.core.player(),
        };
        scene.show_time(&Shown::get(&self.ui), self.wave_pixels());
    }

    // Slint asks for some of the changes while it builds the page, which must not change then.
    fn draw_later(&self) {
        let page = self.itself.clone();
        let draw = move || with(&page, |page| page.draw());
        let timer = &self.timers.drawing;
        timer.start(TimerMode::SingleShot, Duration::ZERO, draw);
    }

    fn calendar(&self) -> Calendar {
        Calendar::now(self.core.language())
    }

    fn change(&self, change: impl FnOnce(&mut Opened)) {
        if let Some(opened) = &mut *self.opened.borrow_mut() {
            let zoom = opened.zoom;
            change(opened);
            if opened.zoom != zoom {
                self.draw_waves(opened);
            }
        }
        self.draw();
    }

    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&AppCore) -> Result<T, Localized> + Send + 'static,
        done: impl FnOnce(&Rc<Self>, &mut Opened, Result<T, Localized>) + Send + 'static,
    ) {
        let opened = self.opened.borrow();
        let Some((id, path)) = opened
            .as_ref()
            .map(|opened| (opened.id, opened.clip.path.clone()))
        else {
            return;
        };
        self.worker.act(
            vec![path.clone()],
            move |core| noted(work(core), &path),
            move |page, answer| page.player().answered(id, answer, done),
        );
    }

    fn show_copied(&self, opened: &mut Opened, what: CopyOf, copied: Result<(), Localized>) {
        let mut sharing = self.sharing.borrow_mut();
        if matches!(what, CopyOf::Export) {
            opened.export.button_error = None;
        }
        let (shown, error) = match what {
            CopyOf::Clip => (&mut opened.copied, &mut opened.error),
            CopyOf::Export => (&mut opened.export.copied, &mut opened.export.button_error),
            CopyOf::Shared => (&mut opened.export.copied, &mut sharing.error),
        };
        *shown = keep_error(error, copied).is_some();
        if matches!(what, CopyOf::Shared) && *shown {
            sharing.copied();
        }
        let (timer, hide): (_, fn(&Rc<Self>)) = match what {
            CopyOf::Clip => (&self.timers.notice, |page| {
                page.change(|opened| opened.copied = false);
            }),
            CopyOf::Export | CopyOf::Shared => (&self.timers.export, |page| {
                page.change(|opened| opened.export.copied = false);
            }),
        };
        after(&self.itself, timer, NOTICE, hide);
    }

    fn answered<T>(
        self: &Rc<Self>,
        id: u64,
        answer: Result<T, Localized>,
        done: impl FnOnce(&Rc<Self>, &mut Opened, Result<T, Localized>),
    ) {
        if self.shows_player(id) {
            self.change(|opened| done(self, opened, answer));
        } else if let Err(error) = answer {
            window::tell(vec![error]);
        }
    }

    fn shows_player(&self, id: u64) -> bool {
        let opened = self.opened.borrow();
        opened.as_ref().is_some_and(|opened| opened.id == id)
    }

    fn keep(&self, change: impl FnOnce(&mut settings::Player) + Send + 'static) {
        self.ask(
            move |core| core.update(|settings| change(&mut settings.player)),
            |_, opened, kept| {
                keep_error(&mut opened.error, kept);
            },
        );
    }

    fn save_mix(&self) {
        self.timers.mix.stop();
        let unsaved = {
            let mut opened = self.opened.borrow_mut();
            let opened = opened.as_mut().filter(|opened| opened.mix_unsaved);
            opened.map(|opened| {
                opened.mix_unsaved = false;
                (opened.clip.path.clone(), opened.mix.clone())
            })
        };
        if let Some((path, mix)) = unsaved {
            self.ask(
                move |core| core.set_clip_mix(&path, mix),
                |_, opened, saved| {
                    if let Err(error) = saved {
                        opened.error = Some(error);
                    }
                },
            );
        }
    }

    fn wave_pixels(&self) -> f32 {
        self.wave_width.get() * self.ui.window().scale_factor()
    }

    fn picture(&self, peaks: &[u8], zoom: Zoom) -> slint::Image {
        let scale = self.ui.window().scale_factor();
        waves::picture(peaks, zoom, self.wave_width.get(), scale)
    }

    fn draw_waves(&self, opened: &mut Opened) {
        for wave in &mut opened.waves {
            if let Wave::Read { peaks, picture } = wave {
                *picture = self.picture(peaks, opened.zoom);
            }
        }
    }

    fn resize_waves(&self, width: f32) {
        self.wave_width.set(width);
        if let Some(opened) = &mut *self.opened.borrow_mut() {
            self.draw_waves(opened);
        }
        self.draw_later();
    }

    fn connect_models(&self) {
        let shown = Shown::get(&self.ui);
        shown.set_tracks(self.models.tracks.model());
        shown.set_shortcuts(self.models.shortcuts.model());
        shown.set_modes(self.models.precise.model());
        shown.set_sounds(self.models.mixed.model());
        shown.set_cut_ends(self.models.cut_ends.model());
    }

    fn connect_actions(self: &Rc<Self>) {
        let shown = Shown::get(&self.ui);
        shown.on_toggle_favorite(self.on_clip(|page, clip| {
            let favorite = !clip.favorite;
            page.ask(
                move |core| core.set_clip_favorite(&clip.path, favorite),
                move |_, opened, marked| {
                    if keep_error(&mut opened.error, marked).is_some() {
                        opened.clip.favorite = favorite;
                    }
                },
            );
        }));
        shown.on_copy(self.on_clip(|page, clip| {
            page.ask(
                move |core| core.copy_clip(&clip.path),
                |page, opened, copied| page.show_copied(opened, CopyOf::Clip, copied),
            );
        }));
        shown.on_reveal(self.on_clip(|page, clip| {
            page.ask(
                move |core| core.reveal_clip(&clip.path),
                |_, opened, revealed| {
                    keep_error(&mut opened.error, revealed);
                },
            );
        }));
        shown.on_retry_waves(handler(self, |page| page.retry_waves()));
        let page = Rc::downgrade(self);
        shown.on_waves_sized(move |width| with(&page, |page| page.resize_waves(width)));
    }

    fn on_clip(self: &Rc<Self>, act: fn(&Rc<Self>, Clip)) -> impl Fn() + 'static {
        let page = Rc::downgrade(self);
        move || {
            with(&page, |page| {
                page.change(|opened| opened.error = None);
                let opened = page.opened.borrow();
                let clip = opened.as_ref().map(|opened| opened.clip.clone());
                drop(opened);
                if let Some(clip) = clip {
                    act(page, clip);
                }
            });
        }
    }
}

fn on_page(action: impl FnOnce(&Rc<PlayerPage>)) {
    window::with_page(|page| action(page.player()));
}

fn on_player(id: u64, action: impl FnOnce(&Rc<PlayerPage>)) {
    on_page(|page| {
        if page.shows_player(id) {
            action(page);
        }
    });
}

#[cfg(test)]
mod tests;

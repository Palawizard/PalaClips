use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use palaclips_app_core::i18n;
use palaclips_app_core::status::unix_millis;
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::menu::player_shortcuts;
use palaclips_app_core::view::time::Zone;
use palaclips_app_core::{AppCore, settings};
use palaclips_engine::events::Localized;
use palaclips_engine::library::{Clip, TrackFile};
use slint::{ComponentHandle, Global, SharedString, Timer, TimerMode};

use crate::rows::Rows;
use crate::ui::{MainWindow, MenuRow, Player as Shown, PlayerTrack};
use crate::worker::Worker;
use crate::{menus, window};

mod extract;
mod keys;
mod media;
mod playback;
mod scene;
mod stage;
mod state;
mod surface;
mod waves;

use scene::Scene;
pub use state::ClipToPlay;
use state::{Opened, Wave};
use surface::{Area, Surface};

const NOTICE: Duration = Duration::from_secs(6);

#[derive(Default)]
struct Models {
    tracks: Rows<PlayerTrack>,
    troubles: Rows<SharedString>,
    shortcuts: Rows<MenuRow>,
    modes: Rows<MenuRow>,
    sounds: Rows<MenuRow>,
    cut_ends: Rows<MenuRow>,
}

#[derive(Default)]
struct Timers {
    time: Timer,
    mix: Timer,
    notice: Timer,
    export: Timer,
    drawing: Timer,
}

pub struct PlayerPage {
    itself: Weak<Self>,
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    // Reading the sound of a long recording must not delay what someone asks in the meantime.
    waves: RefCell<Option<Worker>>,
    wave_width: Cell<f32>,
    opened: RefCell<Option<Opened>>,
    closing: RefCell<Vec<(u64, Surface)>>,
    area: Cell<Area>,
    covers: Cell<[Area; 2]>,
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
            waves: RefCell::default(),
            wave_width: Cell::default(),
            opened: RefCell::default(),
            closing: RefCell::default(),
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
        self.close();
        let opened = Opened::new(found, &self.core.config().audio, self.core.language());
        let shown = Shown::get(&self.ui);
        shown.set_extract_name(opened.extract.name.as_str().into());
        shown.set_options_open(false);
        let height = self.core.player().tracks_height;
        shown.set_tracks_height(height.map_or(-1, |height| height as i32));
        self.opened.replace(Some(opened));
        self.refresh();
        shown.set_open(true);
        self.read_waves();
    }

    // Gives back the clip that was open.
    pub fn close(&self) -> Option<Clip> {
        self.save_mix();
        let mut opened = self.opened.take()?;
        self.waves.take();
        self.area.take();
        self.timers.time.stop();
        Shown::get(&self.ui).set_open(false);
        self.let_go(opened.id, opened.media.stop(), opened.surface.take());
        Some(opened.clip)
    }

    // The app may stop right after the window, before the worker had time to do it.
    pub fn close_with_the_window(&self) {
        let Some(mut opened) = self.opened.take() else {
            return;
        };
        self.timers.time.stop();
        if opened.mix_unsaved {
            mix_saved(&self.core.set_clip_mix(&opened.clip.path, opened.mix));
        }
        drop(opened.media.stop());
    }

    pub fn path(&self) -> Option<String> {
        let opened = self.opened.borrow();
        opened.as_ref().map(|opened| opened.clip.path.clone())
    }

    pub fn shows(&self, paths: &[String]) -> bool {
        self.path().is_some_and(|path| paths.contains(&path))
    }

    pub fn refresh(&self) {
        let language = self.core.language();
        let models = &self.models;
        let shortcuts = menus::shortcuts(player_shortcuts(language));
        models.shortcuts.replace(shortcuts);
        models.modes.replace(scene::mode_choices(language));
        models.sounds.replace(scene::sound_choices(language));
        models.cut_ends.replace(scene::cut_end_choices(language));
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
        let scene = Scene {
            opened,
            calendar: &calendar,
            audio: &config.audio,
            player: self.core.player(),
        };
        let shown = Shown::get(&self.ui);
        scene.show_clip(&shown);
        scene.show_cut(&shown);
        scene.show_extract(&shown);
        scene.show_time(&shown, self.wave_pixels());
        self.models.troubles.replace(scene.troubles());
        self.models.tracks.replace(scene.tracks());
        self.watch_time(opened);
    }

    fn show_time(&self, opened: &Opened) {
        let scene = Scene {
            opened,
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
        Calendar {
            language: self.core.language(),
            zone: Zone::system(),
            now_ms: unix_millis(),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Opened)) {
        if let Some(opened) = &mut *self.opened.borrow_mut() {
            change(opened);
        }
        self.draw();
    }

    fn after(&self, timer: &Timer, pause: Duration, action: fn(&Rc<Self>)) {
        let page = self.itself.clone();
        timer.start(TimerMode::SingleShot, pause, move || with(&page, action));
    }

    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&AppCore) -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, &mut Opened, T) + Send + 'static,
    ) {
        let id = self.opened.borrow().as_ref().map(|opened| opened.id);
        if let Some(id) = id {
            self.worker.run(work, move |answer| {
                on_player(id, |page| {
                    page.change(|opened| done(page, opened, answer));
                });
            });
        }
    }

    fn keep(&self, change: impl FnOnce(&mut settings::Player) + Send + 'static) {
        self.ask(
            move |core| core.update(|settings| change(&mut settings.player)),
            |_, opened, kept| opened.error = kept.err(),
        );
    }

    fn save_mix(&self) {
        self.timers.mix.stop();
        let mut opened = self.opened.borrow_mut();
        let Some(opened) = opened.as_mut().filter(|opened| opened.mix_unsaved) else {
            return;
        };
        opened.mix_unsaved = false;
        let (path, mix) = (opened.clip.path.clone(), opened.mix.clone());
        self.worker.run(
            move |core| core.set_clip_mix(&path, mix),
            |saved| mix_saved(&saved),
        );
    }

    fn wave_pixels(&self) -> f32 {
        self.wave_width.get() * self.ui.window().scale_factor()
    }

    fn picture(&self, peaks: &[u8]) -> slint::Image {
        let scale = self.ui.window().scale_factor();
        waves::picture(peaks, self.wave_width.get(), scale)
    }

    fn resize_waves(&self, width: f32) {
        self.wave_width.set(width);
        if let Some(opened) = &mut *self.opened.borrow_mut() {
            for wave in &mut opened.waves {
                if let Wave::Read { peaks, picture } = wave {
                    *picture = self.picture(peaks);
                }
            }
        }
        self.draw_later();
    }

    fn read_waves(&self) {
        let opened = self.opened.borrow();
        let Some((id, path)) = opened
            .as_ref()
            .filter(|opened| !opened.kinds.is_empty())
            .map(|opened| (opened.id, opened.clip.path.clone()))
        else {
            return;
        };
        drop(opened);
        match Worker::start(&self.core) {
            Ok(worker) => {
                worker.run(
                    move |core| core.prepare_player(&path),
                    move |files| on_player(id, |page| page.waves_ready(files)),
                );
                self.waves.replace(Some(worker));
            }
            Err(error) => {
                tracing::error!(%error, "formes d'onde non lues");
                self.waves_failed(Localized::new("internal_error"));
            }
        }
    }

    fn waves_ready(&self, files: Result<Vec<TrackFile>, Localized>) {
        match files {
            Ok(files) => self.read_wave(0, files.into()),
            Err(error) => self.waves_failed(error),
        }
    }

    fn waves_failed(&self, error: Localized) {
        self.change(|opened| opened.waves_error = Some(error));
    }

    // One track at a time: the reading stops there when the clip is closed.
    fn read_wave(&self, index: usize, files: Arc<[TrackFile]>) {
        let id = self.opened.borrow().as_ref().map(|opened| opened.id);
        let waves = self.waves.borrow();
        let (Some(id), Some(waves)) = (id, &*waves) else {
            return;
        };
        if index >= files.len() {
            return;
        }
        let asked = files.clone();
        waves.run(
            move |core| core.track_peaks(&asked[index].path),
            move |peaks| {
                on_player(id, |page| {
                    page.wave_read(index, peaks);
                    page.read_wave(index + 1, files);
                });
            },
        );
    }

    fn wave_read(&self, index: usize, peaks: Result<Vec<u8>, Localized>) {
        self.change(|opened| match peaks {
            Ok(peaks) => {
                if let Some(wave) = opened.waves.get_mut(index) {
                    let picture = self.picture(&peaks);
                    *wave = Wave::Read { peaks, picture };
                }
            }
            Err(error) => opened.waves_error = Some(error),
        });
    }

    fn connect_models(&self) {
        let shown = Shown::get(&self.ui);
        shown.set_tracks(self.models.tracks.model());
        shown.set_troubles(self.models.troubles.model());
        shown.set_shortcuts(self.models.shortcuts.model());
        shown.set_modes(self.models.modes.model());
        shown.set_sounds(self.models.sounds.model());
        shown.set_cut_ends(self.models.cut_ends.model());
    }

    fn connect_actions(self: &Rc<Self>) {
        let shown = Shown::get(&self.ui);
        shown.on_toggle_favorite(self.on_clip(|page, clip| {
            let favorite = !clip.favorite;
            page.ask(
                move |core| core.set_clip_favorite(&clip.path, favorite),
                move |_, opened, marked| match marked {
                    Ok(()) => opened.clip.favorite = favorite,
                    Err(error) => opened.error = Some(error),
                },
            );
        }));
        shown.on_copy(self.on_clip(|page, clip| {
            page.ask(
                move |core| core.copy_clip(&clip.path),
                |page, opened, copied| {
                    opened.copied = copied.is_ok();
                    opened.error = copied.err();
                    page.after(&page.timers.notice, NOTICE, |page| {
                        page.change(|opened| opened.copied = false);
                    });
                },
            );
        }));
        shown.on_reveal(self.on_clip(|page, clip| {
            page.ask(
                move |core| core.reveal_clip(&clip.path),
                |_, opened, revealed| opened.error = revealed.err(),
            );
        }));
        shown.on_retry_waves(self.handler(|page| {
            page.change(|opened| opened.waves_error = None);
            page.read_waves();
        }));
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

    fn picker(self: &Rc<Self>, pick: fn(&Rc<Self>, usize)) -> impl Fn(i32) + 'static {
        let page = Rc::downgrade(self);
        move |index| with(&page, |page| pick(page, index as usize))
    }

    fn handler(self: &Rc<Self>, action: fn(&Rc<Self>)) -> impl Fn() + 'static {
        let page = Rc::downgrade(self);
        move || with(&page, action)
    }
}

fn mix_saved(saved: &Result<(), Localized>) {
    if let Err(error) = saved {
        let error = i18n::render(i18n::Language::Fr, error);
        tracing::warn!(error, "mixage du clip non enregistré");
    }
}

fn with(page: &Weak<PlayerPage>, action: impl FnOnce(&Rc<PlayerPage>)) {
    if let Some(page) = page.upgrade() {
        action(&page);
    }
}

fn on_page(action: impl FnOnce(&Rc<PlayerPage>)) {
    window::with_page(|page| action(page.player()));
}

fn on_player(id: u64, action: impl FnOnce(&Rc<PlayerPage>)) {
    on_page(|page| {
        let opened = page.opened.borrow().as_ref().map(|opened| opened.id);
        if opened == Some(id) {
            action(page);
        }
    });
}

#[cfg(test)]
mod tests;

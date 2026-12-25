use std::path::Path;
use std::rc::Rc;

use palaclips_app_core::view::stage::{tracks_height, video_height};
use palaclips_engine::EngineError;
use palaclips_engine::player::Player;
use slint::{ComponentHandle, Global};

use super::media::Playback;
use super::state::Opened;
use super::surface::{Area, Pixels, Surface, window_of};
use super::{PlayerPage, on_page, on_player};
use crate::app;
use crate::ui::{Cover, Player as Shown};
use crate::wiring::{handler, with};

impl PlayerPage {
    pub(super) fn connect_stage(self: &Rc<Self>) {
        let shown = Shown::get(&self.ui);
        shown.on_video_height(|window, room, lanes, tracks| {
            video_height(window, room, lanes, u32::try_from(tracks).ok())
        });
        shown.on_toggle_fullscreen(handler(self, |page| page.toggle_fullscreen()));
        let page = Rc::downgrade(self);
        shown.on_video_placed(move |x, y, width, height| {
            with(&page, |page| {
                page.area.set(Area {
                    x,
                    y,
                    width,
                    height,
                });
                page.place();
            });
        });
        let page = Rc::downgrade(self);
        shown.on_resize_tracks(move |room, video| {
            with(&page, |page| {
                Shown::get(&page.ui).set_tracks_height(tracks_height(room, video) as i32);
            });
        });
        shown.on_tracks_resized(handler(self, |page| {
            let height = Shown::get(&page.ui).get_tracks_height();
            page.keep(move |player| player.tracks_height = u32::try_from(height).ok());
        }));
        shown.on_toggle_tracks(handler(self, |page| {
            let shown = Shown::get(&page.ui);
            let folded = !shown.get_tracks_folded();
            shown.set_tracks_folded(folded);
            page.keep(move |player| player.tracks_folded = folded);
        }));
        let cover = Cover::get(&self.ui);
        cover.on_menu(self.covers(0));
        cover.on_tip(self.covers(1));
        cover.on_dialog(self.covers(2));
        cover.on_controls(self.covers(3));
    }

    pub(super) fn toggle_fullscreen(&self) {
        self.set_fullscreen(!Shown::get(&self.ui).get_fullscreen());
    }

    pub(super) fn set_fullscreen(&self, fullscreen: bool) {
        let shown = Shown::get(&self.ui);
        if shown.get_fullscreen() != fullscreen {
            self.ui.window().set_fullscreen(fullscreen);
            shown.set_fullscreen(fullscreen);
        }
    }

    fn covers(self: &Rc<Self>, which: usize) -> impl Fn(f32, f32, f32, f32) + 'static {
        let page = Rc::downgrade(self);
        move |x, y, width, height| {
            with(&page, |page| {
                let mut covers = page.covers.get();
                covers[which] = Area {
                    x,
                    y,
                    width,
                    height,
                };
                page.covers.set(covers);
                if let Some(opened) = &mut *page.opened.borrow_mut() {
                    page.open_holes(opened);
                }
            });
        }
    }

    // The first place given to the video opens it: only then is its size known.
    pub fn place(&self) {
        let area = self.area.get();
        let mut opened = self.opened.borrow_mut();
        let Some(opened) = &mut *opened else {
            return;
        };
        if area.is_empty() || opened.released || opened.failure.is_some() {
            return;
        }
        let place = area.in_pixels(self.ui.window().scale_factor());
        match &mut opened.surface {
            None => self.start(opened, place),
            Some(surface) => match surface.place(place) {
                Ok(true) => opened.media.redraw(),
                Ok(false) => {}
                Err(error) => tracing::warn!(%error, "vidéo mal placée dans la fenêtre"),
            },
        }
        self.open_holes(opened);
    }

    fn start(&self, opened: &mut Opened, place: Pixels) {
        let Some(parent) = window_of(self.ui.window()) else {
            tracing::warn!("la fenêtre de l'app n'est pas encore là pour la vidéo");
            return;
        };
        let started = parent
            .and_then(|parent| Surface::new(parent, place).map_err(|error| error.to_string()))
            .map_err(EngineError::PlaybackScreenLost)
            .and_then(|surface| {
                let id = opened.id;
                let (gains, from) = self.first_sound(opened);
                let path = Path::new(&opened.clip.path);
                let player = Player::open(path, surface.window(), &gains, from, move |event| {
                    app::on_main_thread(move || on_player(id, |page| page.event(event)));
                })?;
                let player: Box<dyn Playback> = Box::new(player);
                Ok((Some(surface), player))
            });
        self.started(opened, started);
    }

    pub(super) fn first_sound(&self, opened: &Opened) -> (Vec<f32>, f64) {
        (self.gains(opened), opened.media.position())
    }

    pub(super) fn started(
        &self,
        opened: &mut Opened,
        started: Result<(Option<Surface>, Box<dyn Playback>), EngineError>,
    ) {
        match started {
            Ok((surface, player)) => {
                if std::mem::take(&mut opened.plays) {
                    player.play();
                }
                opened.surface = surface;
                opened.media.start(player);
                self.watch_time(opened);
            }
            Err(error) => {
                tracing::warn!(%error, path = opened.clip.path, "lecture impossible");
                opened.failure = Some(error.localized());
                self.draw_later();
            }
        }
    }

    fn open_holes(&self, opened: &mut Opened) {
        let scale = self.ui.window().scale_factor();
        let holes = self.covers.get().map(|area| area.in_pixels(scale));
        if let Some(surface) = &mut opened.surface
            && let Err(error) = surface.show_through(&holes)
        {
            tracing::warn!(%error, "la vidéo cache un menu ou une infobulle");
        }
    }

    // The player waits for its threads: that is not the time of the window, but destroying the surface is.
    pub(super) fn stop_reading(&self, opened: &mut Opened) {
        self.let_go(opened.media.stop(), opened.surface.take());
        // The image that the mouse waited for will never come.
        opened.scrub.loaded(&mut opened.media);
    }

    pub(super) fn let_go(&self, player: Option<Box<dyn Playback>>, surface: Option<Surface>) {
        // A clip opened again after a failure has a second player: each one ends on its own.
        let id = self.ends.get() + 1;
        self.ends.set(id);
        if let Some(surface) = surface {
            surface.hide();
            self.closing.borrow_mut().push((id, surface));
        }
        let ending = end(player, move || {
            app::on_main_thread(move || on_page(|page| page.closed(id)));
        });
        if ending.is_err() {
            self.closed(id);
        }
    }

    fn closed(&self, id: u64) {
        self.closing
            .borrow_mut()
            .retain(|(closing, _)| *closing != id);
    }
}

pub(super) fn end(
    player: Option<Box<dyn Playback>>,
    then: impl FnOnce() + Send + 'static,
) -> std::io::Result<()> {
    let ending = std::thread::Builder::new()
        .name("palaclips-player-end".into())
        .spawn(move || {
            drop(player);
            then();
        });
    ending.map(drop).inspect_err(|error| {
        tracing::warn!(%error, "lecteur fermé dans le fil de la fenêtre");
    })
}

use std::rc::Rc;
use std::time::{Duration, Instant};

use palaclips_app_core::settings::AtCutEnd;
use palaclips_app_core::view::cut::CutEdge;
use palaclips_app_core::view::scrub::scrub_time;
use palaclips_engine::player::Event;
use slint::language::KeyEvent;
use slint::{Global, SharedString, TimerMode};

use super::PlayerPage;
use super::keys::{Command, command, edge_step, stays_on_a_slider};
use super::state::Opened;
use crate::ui::{CutSide, Player as Shown};
use crate::wiring::{after, handler, indexed, on, with};

const TICK: Duration = Duration::from_millis(33);
const MIX_PAUSE: Duration = Duration::from_millis(400);

impl PlayerPage {
    pub(super) fn connect_playback(self: &Rc<Self>) {
        let shown = Shown::get(&self.ui);
        shown.on_toggle(handler(self, |page| page.toggle()));
        shown.on_scrub_start(self.pointer(|opened, seconds| {
            opened
                .scrub
                .start(&mut opened.media, seconds, Instant::now());
        }));
        shown.on_scrub_move(self.pointer(|opened, seconds| {
            opened
                .scrub
                .move_to(&mut opened.media, seconds, Instant::now());
        }));
        shown.on_scrub_end(handler(self, |page| {
            page.change(|opened| opened.scrub.end(&mut opened.media));
        }));
        let page = Rc::downgrade(self);
        shown.on_step(move |seconds| {
            with(&page, |page| {
                page.change(|opened| opened.seek(opened.position() + f64::from(seconds)));
            });
        });
        let page = Rc::downgrade(self);
        shown.on_key(move |event| page.upgrade().is_some_and(|page| page.key(&event)));
        shown.on_stays_on_a_slider(|event| stays_on_a_slider(&event));
        shown.on_retry(handler(self, |page| {
            page.change(Opened::forget_failure);
            page.place();
            let opened = page.opened.borrow();
            let waves_failed = opened.as_ref().is_some_and(|it| it.waves_error.is_some());
            drop(opened);
            if waves_failed {
                page.retry_waves();
            }
        }));
        let page = Rc::downgrade(self);
        on!(shown, page, on_pick_cut_end, |page, index| {
            if let Some(at_cut_end) = page.models.cut_ends.at(index) {
                page.keep(move |player| player.at_cut_end = at_cut_end);
            }
        });
        self.connect_zoom(&shown);
        self.connect_cut(&shown);
        self.connect_mix(&shown);
        self.connect_volume(&shown);
    }

    fn connect_cut(self: &Rc<Self>, shown: &Shown<'_>) {
        let page = Rc::downgrade(self);
        shown.on_move_cut(move |side, x, width| {
            with(&page, |page| {
                page.change(|opened| {
                    let seconds = scrub_time(x.into(), width.into(), opened.zoom, &[]);
                    opened.drag_edge(edge_of(side), seconds, Instant::now());
                });
            });
        });
        shown.on_release_cut(handler(self, |page| {
            let at_cut_end = page.at_cut_end();
            page.change(|opened| opened.drop_edge(at_cut_end, Instant::now()));
        }));
        let page = Rc::downgrade(self);
        shown.on_type_cut(move |side, typed| {
            let page = page.upgrade();
            page.map_or(typed.clone(), |page| page.type_cut(edge_of(side), &typed))
        });
        let page = Rc::downgrade(self);
        shown.on_cut_key(move |side, event| {
            page.upgrade()
                .is_some_and(|page| page.nudge(edge_of(side), &event))
        });
    }

    fn connect_mix(self: &Rc<Self>, shown: &Shown<'_>) {
        shown.on_mute(indexed(self, |page, index| {
            page.change_mix(|opened, player| {
                opened.change_track(index, player, |track| track.mute = !track.mute);
            });
        }));
        shown.on_solo(indexed(self, |page, index| {
            page.change_mix(|opened, player| {
                opened.change_track(index, player, |track| track.solo = !track.solo);
            });
        }));
        let page = Rc::downgrade(self);
        shown.on_set_volume(move |index, volume| {
            with(&page, |page| {
                page.change_mix(|opened, player| {
                    let volume = (volume / 100.0).clamp(0.0, 1.0);
                    opened.change_track(index as usize, player, |track| track.volume = volume);
                });
            });
        });
    }

    fn pointer(self: &Rc<Self>, act: fn(&mut Opened, f64)) -> impl Fn(f32, f32) + 'static {
        let page = Rc::downgrade(self);
        move |x, width| {
            with(&page, |page| {
                page.change(|opened| {
                    let edges = [opened.cut.start, opened.cut.end];
                    let seconds = scrub_time(x.into(), width.into(), opened.zoom, &edges);
                    act(opened, seconds);
                });
            });
        }
    }

    fn at_cut_end(&self) -> AtCutEnd {
        self.core.player().at_cut_end
    }

    fn toggle(self: &Rc<Self>) {
        let at_cut_end = self.at_cut_end();
        self.change(|opened| {
            if opened.failure.is_none() {
                opened.toggle(at_cut_end);
            }
        });
    }

    fn key(self: &Rc<Self>, event: &KeyEvent) -> bool {
        let Some(command) = command(event) else {
            return false;
        };
        let shown = Shown::get(&self.ui);
        match command {
            Command::Toggle => self.toggle(),
            Command::Seconds(by) => self.change(|opened| opened.seek(opened.position() + by)),
            Command::Frames(by) => {
                self.change(|opened| opened.seek(opened.position() + by * opened.frame()));
            }
            Command::GoTo(edge) => self.change(|opened| opened.seek(opened.cut.edge(edge))),
            Command::Cut(edge) => {
                self.change(|opened| opened.move_edge(edge, opened.position()));
            }
            Command::Sound => self.set_loudness(self.loudness.get().turned()),
            Command::Louder(by) => self.set_loudness(self.loudness.get().moved(by)),
            Command::Fullscreen => self.toggle_fullscreen(),
            Command::Export => {
                // What it says about itself is on the page, not over the video.
                self.set_fullscreen(false);
                shown.invoke_export();
            }
            Command::Copy => shown.invoke_copy(),
            Command::Trash => shown.invoke_trash(),
            Command::Beside(step) => shown.invoke_open_beside(step),
            Command::Back => self.step_back(),
        }
        true
    }

    pub fn step_back(&self) {
        let shown = Shown::get(&self.ui);
        if shown.get_fullscreen() {
            self.set_fullscreen(false);
        } else {
            shown.invoke_back();
        }
    }

    fn nudge(self: &Rc<Self>, edge: CutEdge, event: &KeyEvent) -> bool {
        let frame = self.opened.borrow().as_ref().map(Opened::frame);
        let Some(step) = frame.and_then(|frame| edge_step(event, frame)) else {
            return false;
        };
        self.change(|opened| {
            opened.move_edge(edge, opened.cut.edge(edge) + step);
            opened.seek(opened.cut.edge(edge));
        });
        true
    }

    fn type_cut(self: &Rc<Self>, edge: CutEdge, typed: &str) -> SharedString {
        self.change(|opened| opened.type_edge(edge, typed));
        let opened = self.opened.borrow();
        let time = opened.as_ref().map(|opened| opened.edge_time(edge));
        time.unwrap_or_default().into()
    }

    fn change_mix(
        self: &Rc<Self>,
        change: impl FnOnce(&mut Opened, palaclips_app_core::settings::Player),
    ) {
        let player = self.core.player();
        self.change(|opened| {
            change(opened, player);
            self.play_the_mix(opened);
        });
        after(&self.itself, &self.timers.mix, MIX_PAUSE, |page| {
            page.save_mix()
        });
    }

    pub(super) fn event(self: &Rc<Self>, event: Event) {
        let at_cut_end = self.at_cut_end();
        self.change(|opened| match event {
            Event::Opened {
                duration_secs,
                readable_tracks,
            } => opened.measured(duration_secs, readable_tracks),
            Event::Shown { .. } => {
                opened.troubles.unreadable_image = false;
                opened.scrub.loaded(&mut opened.media);
            }
            Event::Unreadable { .. } => {
                opened.troubles.unreadable_image = true;
                opened.scrub.loaded(&mut opened.media);
            }
            Event::TrackTooLate { track } => opened.late.push(track),
            Event::SoundUnreadable { track } => {
                if !opened.damaged.contains(&track) {
                    opened.damaged.push(track);
                }
            }
            Event::Audible(audible) => opened.troubles.no_output = !audible,
            Event::Ended { incomplete } => {
                opened.troubles.incomplete = incomplete;
                opened.ended(at_cut_end);
            }
            Event::Failed(error) => {
                tracing::warn!(%error, path = opened.clip.path, "playback stopped");
                opened.failure = Some(error.localized());
                self.stop_reading(opened);
            }
        });
    }

    pub(super) fn watch_time(&self, opened: &Opened) {
        let timer = &self.timers.time;
        if !opened.moves() {
            timer.stop();
        } else if !timer.running() {
            let page = self.itself.clone();
            timer.start(TimerMode::Repeated, TICK, move || {
                with(&page, |page| page.tick())
            });
        }
    }

    pub(super) fn tick(&self) {
        let at_cut_end = self.at_cut_end();
        let mut opened = self.opened.borrow_mut();
        let Some(opened) = &mut *opened else {
            return self.timers.time.stop();
        };
        let zoom = opened.zoom;
        opened.tick(at_cut_end, Instant::now());
        if opened.zoom == zoom {
            self.show_time(opened);
        } else {
            self.draw_waves(opened);
            self.draw_later();
        }
        self.watch_time(opened);
    }
}

pub(super) fn edge_of(side: CutSide) -> CutEdge {
    match side {
        CutSide::Start => CutEdge::Start,
        CutSide::End => CutEdge::End,
    }
}

use std::time::{Duration, Instant};

use super::zoom::Zoom;

const SNAP_PX: f64 = 8.0;
const SETTLE: Duration = Duration::from_millis(120);

pub fn scrub_time(x: f64, width: f64, zoom: Zoom, edges: &[f64]) -> f64 {
    if width <= 0.0 {
        return zoom.from();
    }
    let x = x.clamp(0.0, width);
    let close = |edge: f64| (zoom.share_of(edge) * width - x).abs() <= SNAP_PX;
    let edge = edges.iter().copied();
    edge.filter(|edge| zoom.shows(*edge))
        .find(|edge| close(*edge))
        .unwrap_or_else(|| zoom.seconds_at(x / width))
}

pub trait ScrubMedia {
    fn playing(&self) -> bool;
    fn hold(&mut self);
    fn paint(&mut self, seconds: f64);
    fn seek(&mut self, seconds: f64) -> bool;
    fn release(&mut self, resume: bool);
}

#[derive(Debug, Default)]
pub struct ScrubSession {
    active: bool,
    resume: bool,
    loading: bool,
    next: Option<f64>,
    releasing: bool,
    settles_at: Option<Instant>,
    position: f64,
}

impl ScrubSession {
    pub fn scrubbing(&self) -> bool {
        self.active || self.releasing
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn resumes(&self) -> bool {
        self.active && self.resume
    }

    pub fn settles_at(&self) -> Option<Instant> {
        self.settles_at
    }

    pub fn start(&mut self, media: &mut impl ScrubMedia, seconds: f64, now: Instant) {
        if !self.scrubbing() {
            self.resume = media.playing();
            media.hold();
        }
        self.active = true;
        self.releasing = false;
        self.move_to(media, seconds, now);
    }

    pub fn move_to(&mut self, media: &mut impl ScrubMedia, seconds: f64, now: Instant) {
        if !self.active {
            return;
        }
        self.position = seconds;
        media.paint(seconds);
        self.settles_at = Some(now + SETTLE);
    }

    pub fn tick(&mut self, media: &mut impl ScrubMedia, now: Instant) {
        if self.settles_at.is_some_and(|at| now >= at) {
            self.settles_at = None;
            self.load(media, self.position);
        }
    }

    pub fn end(&mut self, media: &mut impl ScrubMedia) {
        if !self.active {
            return;
        }
        self.settles_at = None;
        self.active = false;
        self.releasing = true;
        self.load(media, self.position);
        if !self.loading {
            self.finish(media);
        }
    }

    pub fn loaded(&mut self, media: &mut impl ScrubMedia) {
        self.loading = false;
        if let Some(seconds) = self.next.take() {
            self.load(media, seconds);
            if self.loading {
                return;
            }
        }
        if self.releasing {
            self.finish(media);
        }
    }

    fn load(&mut self, media: &mut impl ScrubMedia, seconds: f64) {
        if self.loading {
            self.next = Some(seconds);
        } else {
            self.loading = media.seek(seconds);
        }
    }

    fn finish(&mut self, media: &mut impl ScrubMedia) {
        self.releasing = false;
        media.release(self.resume);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: f64 = 1000.0;
    const LENGTH: f64 = 100.0;

    #[test]
    fn a_click_on_a_track_seeks_to_that_moment() {
        assert_eq!(scrub_time(250.0, WIDTH, Zoom::whole(LENGTH), &[]), 25.0);
    }

    #[test]
    fn a_click_on_a_closer_view_seeks_inside_the_part_that_is_shown() {
        let zoom = Zoom::whole(LENGTH).closer(10.0, 0.5);
        assert_eq!(scrub_time(250.0, WIDTH, zoom, &[]), 47.5);
        assert_eq!(scrub_time(-50.0, WIDTH, zoom, &[]), 45.0);
        assert_eq!(scrub_time(1200.0, WIDTH, zoom, &[]), 55.0);
        assert_eq!(scrub_time(503.0, WIDTH, zoom, &[50.0]), 50.0);
        assert_eq!(scrub_time(2.0, WIDTH, zoom, &[44.99]), 45.02);
    }

    #[test]
    fn the_playhead_snaps_to_the_cut_when_it_passes_close() {
        let (edges, whole) = ([40.0, 80.0], Zoom::whole(LENGTH));
        assert_eq!(scrub_time(400.0 + SNAP_PX, WIDTH, whole, &edges), 40.0);
        assert_eq!(scrub_time(800.0 - SNAP_PX, WIDTH, whole, &edges), 80.0);
        let past = scrub_time(400.0 + SNAP_PX + 1.0, WIDTH, whole, &edges);
        assert!((past - 40.9).abs() < 0.005);
    }

    #[test]
    fn dragging_past_the_ends_stays_inside_the_clip() {
        let whole = Zoom::whole(LENGTH);
        assert_eq!(scrub_time(-50.0, WIDTH, whole, &[]), 0.0);
        assert_eq!(scrub_time(1200.0, WIDTH, whole, &[]), 100.0);
        assert_eq!(scrub_time(10.0, 0.0, whole, &[]), 0.0);
    }

    #[derive(Debug, Default)]
    struct FakeMedia {
        playing: bool,
        cannot_seek: bool,
        painted: Vec<f64>,
        seeks: Vec<f64>,
        held: usize,
        released: Vec<bool>,
    }

    impl ScrubMedia for FakeMedia {
        fn playing(&self) -> bool {
            self.playing
        }

        fn hold(&mut self) {
            self.held += 1;
        }

        fn paint(&mut self, seconds: f64) {
            self.painted.push(seconds);
        }

        fn seek(&mut self, seconds: f64) -> bool {
            self.seeks.push(seconds);
            !self.cannot_seek
        }

        fn release(&mut self, resume: bool) {
            self.released.push(resume);
        }
    }

    struct Scene {
        media: FakeMedia,
        scrub: ScrubSession,
        now: Instant,
    }

    impl Scene {
        fn new(media: FakeMedia) -> Self {
            Self {
                media,
                scrub: ScrubSession::default(),
                now: Instant::now(),
            }
        }

        fn paused() -> Self {
            Self::new(FakeMedia::default())
        }

        fn playing() -> Self {
            Self::new(FakeMedia {
                playing: true,
                ..FakeMedia::default()
            })
        }

        fn start(&mut self, seconds: f64) {
            self.scrub.start(&mut self.media, seconds, self.now);
        }

        fn move_to(&mut self, seconds: f64) {
            self.scrub.move_to(&mut self.media, seconds, self.now);
        }

        fn wait(&mut self, time: Duration) {
            self.now += time;
            self.scrub.tick(&mut self.media, self.now);
        }

        fn end(&mut self) {
            self.scrub.end(&mut self.media);
        }

        fn loaded(&mut self) {
            self.scrub.loaded(&mut self.media);
        }
    }

    #[test]
    fn the_cursor_follows_every_move_without_loading_the_video() {
        let mut scene = Scene::paused();
        scene.start(1.0);
        for seconds in [2.0, 3.0, 4.0, 5.0] {
            scene.wait(SETTLE / 4);
            scene.move_to(seconds);
        }
        assert_eq!(scene.media.painted, [1.0, 2.0, 3.0, 4.0, 5.0]);
        assert!(scene.media.seeks.is_empty());
        assert_eq!(scene.scrub.position(), 5.0);
    }

    #[test]
    fn a_still_pointer_loads_the_frame_after_the_settle_delay() {
        let mut scene = Scene::paused();
        scene.start(1.0);
        scene.move_to(7.0);
        scene.wait(SETTLE - Duration::from_millis(1));
        assert!(scene.media.seeks.is_empty());
        assert!(scene.scrub.settles_at().is_some());
        scene.wait(Duration::from_millis(1));
        assert_eq!(scene.media.seeks, [7.0]);
        assert_eq!(scene.scrub.settles_at(), None);
    }

    #[test]
    fn only_one_load_runs_and_the_latest_position_wins() {
        let mut scene = Scene::paused();
        scene.start(1.0);
        scene.wait(SETTLE);
        for seconds in [2.0, 3.0, 4.0] {
            scene.move_to(seconds);
            scene.wait(SETTLE);
        }
        assert_eq!(scene.media.seeks, [1.0]);
        scene.loaded();
        assert_eq!(scene.media.seeks, [1.0, 4.0]);
        scene.loaded();
        assert_eq!(scene.media.seeks, [1.0, 4.0]);
    }

    #[test]
    fn release_loads_the_exact_position_then_hands_back_the_video() {
        let mut scene = Scene::playing();
        scene.start(1.0);
        scene.move_to(9.5);
        scene.end();
        assert_eq!(scene.media.seeks, [9.5]);
        assert!(scene.media.released.is_empty());
        assert!(scene.scrub.scrubbing());
        scene.wait(SETTLE * 2);
        assert_eq!(scene.media.seeks, [9.5]);
        scene.loaded();
        assert_eq!(scene.media.released, [true]);
        assert!(!scene.scrub.scrubbing());
        assert_eq!(scene.media.held, 1);
    }

    #[test]
    fn release_waits_for_the_load_in_flight_before_the_final_one() {
        let mut scene = Scene::paused();
        scene.start(1.0);
        scene.wait(SETTLE);
        scene.move_to(6.0);
        scene.end();
        assert_eq!(scene.media.seeks, [1.0]);
        scene.loaded();
        assert_eq!(scene.media.seeks, [1.0, 6.0]);
        assert!(scene.media.released.is_empty());
        scene.loaded();
        assert_eq!(scene.media.released, [false]);
    }

    #[test]
    fn grabbing_again_before_the_final_load_keeps_one_hold_and_the_first_play_state() {
        let mut scene = Scene::playing();
        scene.start(1.0);
        scene.end();
        scene.start(3.0);
        scene.loaded();
        assert!(scene.media.released.is_empty());
        scene.end();
        scene.loaded();
        assert_eq!(scene.media.held, 1);
        assert_eq!(scene.media.released, [true]);
    }

    #[test]
    fn a_video_that_cannot_seek_yet_is_released_at_once() {
        let mut scene = Scene::new(FakeMedia {
            cannot_seek: true,
            ..FakeMedia::default()
        });
        scene.start(2.0);
        scene.end();
        assert_eq!(scene.media.released, [false]);
    }
}

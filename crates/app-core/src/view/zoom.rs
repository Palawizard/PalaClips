pub const NARROWEST_SECS: f64 = 1.0;
const LEAD: f64 = 0.1;

// The part of the clip that the time bar and the waves show, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Zoom {
    from: f64,
    span: f64,
    duration: f64,
}

impl Zoom {
    pub fn whole(duration: f64) -> Self {
        let duration = duration.max(0.0);
        Self {
            from: 0.0,
            span: duration,
            duration,
        }
    }

    pub fn from(self) -> f64 {
        self.from
    }

    pub fn span(self) -> f64 {
        self.span
    }

    pub fn is_whole(self) -> bool {
        self.span >= self.duration
    }

    pub fn is_narrowest(self) -> bool {
        self.span <= self.narrowest()
    }

    // Below 0 or above 1 when this moment is out of sight.
    pub fn share_of(self, seconds: f64) -> f64 {
        if self.span > 0.0 {
            (seconds.clamp(0.0, self.duration) - self.from) / self.span
        } else {
            0.0
        }
    }

    pub fn seconds_at(self, share: f64) -> f64 {
        self.from + share * self.span
    }

    pub fn shows(self, seconds: f64) -> bool {
        (0.0..=1.0).contains(&self.share_of(seconds))
    }

    // What is at this share of the width stays there.
    pub fn closer(self, times: f64, share: f64) -> Self {
        let span = (self.span / times).clamp(self.narrowest(), self.duration);
        self.placed(self.seconds_at(share) - share * span, span)
    }

    // Around the playhead when it is in sight, or else around the middle.
    pub fn closer_to(self, seconds: f64, times: f64) -> Self {
        let share = if self.shows(seconds) {
            self.share_of(seconds)
        } else {
            0.5
        };
        self.closer(times, share)
    }

    pub fn scrolled(self, share: f64) -> Self {
        self.placed(self.seconds_at(share), self.span)
    }

    pub fn showing(self, seconds: f64) -> Self {
        if self.shows(seconds) {
            self
        } else {
            self.placed(seconds - LEAD * self.span, self.span)
        }
    }

    // The playhead stays in sight, except after someone looked away from it.
    pub fn following(self, before: f64, now: f64) -> Self {
        if self.shows(before) {
            self.showing(now)
        } else {
            self
        }
    }

    // The library only knows about how long the clip is: the player tells it exactly.
    pub fn fitted(self, duration: f64) -> Self {
        let whole = Self::whole(duration);
        if self.is_whole() {
            whole
        } else {
            whole.placed(self.from, self.span.min(whole.span))
        }
    }

    fn narrowest(self) -> f64 {
        NARROWEST_SECS.min(self.duration)
    }

    fn placed(self, from: f64, span: f64) -> Self {
        Self {
            from: from.clamp(0.0, (self.duration - span).max(0.0)),
            span,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn seen(zoom: Zoom) -> (f64, f64) {
        (zoom.from(), zoom.from() + zoom.span())
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn a_view_stays_in_the_clip_and_gives_back_each_moment(
            duration in 0.1..7200.0_f64,
            moves in prop::collection::vec((0.1..10.0_f64, -1.0..2.0_f64), 0..8),
            at in 0.0..=1.0_f64,
        ) {
            let mut zoom = Zoom::whole(duration);
            for (times, share) in moves {
                zoom = zoom.closer(times, share.clamp(0.0, 1.0)).scrolled(share);
                let (from, to) = seen(zoom);
                prop_assert!(from >= 0.0 && to <= duration + 1e-6, "{zoom:?}");
                prop_assert!(zoom.span() >= NARROWEST_SECS.min(duration), "{zoom:?}");
            }
            let seconds = duration * at;
            prop_assert!((zoom.seconds_at(zoom.share_of(seconds)) - seconds).abs() < 1e-6);
        }
    }

    #[test]
    fn the_moment_under_the_pointer_stays_there() {
        let whole = Zoom::whole(100.0);
        let closer = whole.closer(4.0, 0.6);
        assert_eq!(seen(closer), (45.0, 70.0));
        assert_eq!(closer.seconds_at(0.6), 60.0);
        assert_eq!(closer.share_of(60.0), 0.6);
        assert_eq!(seen(closer.closer(0.5, 0.6)), (30.0, 80.0));
    }

    #[test]
    fn a_zoom_goes_from_the_whole_clip_to_one_second() {
        let whole = Zoom::whole(100.0);
        assert!(whole.is_whole() && !whole.is_narrowest());
        assert_eq!(whole.closer(0.5, 0.3), whole);
        let narrowest = whole.closer(1e6, 1.0);
        assert_eq!(seen(narrowest), (99.0, 100.0));
        assert!(narrowest.is_narrowest() && !narrowest.is_whole());
        assert_eq!(narrowest.closer(2.0, 0.5), narrowest);
        assert_eq!(narrowest.closer(1e-6, 0.5), whole);
    }

    #[test]
    fn a_clip_shorter_than_one_second_is_always_whole() {
        for duration in [0.0, 0.4, 1.0] {
            let whole = Zoom::whole(duration);
            assert!(whole.is_whole() && whole.is_narrowest(), "{duration}");
            assert_eq!(whole.closer(2.0, 0.5), whole, "{duration}");
            assert_eq!(whole.scrolled(0.5), whole, "{duration}");
        }
        assert_eq!(Zoom::whole(0.0).share_of(3.0), 0.0);
        assert_eq!(Zoom::whole(-2.0), Zoom::whole(0.0));
    }

    #[test]
    fn scrolling_stops_at_both_ends_of_the_clip() {
        let zoom = Zoom::whole(100.0).closer(10.0, 0.5);
        assert_eq!(seen(zoom), (45.0, 55.0));
        assert_eq!(seen(zoom.scrolled(0.5)), (50.0, 60.0));
        assert_eq!(seen(zoom.scrolled(-9.0)), (0.0, 10.0));
        assert_eq!(seen(zoom.scrolled(9.0)), (90.0, 100.0));
    }

    #[test]
    fn a_moment_out_of_sight_is_brought_back_with_what_follows_it() {
        let zoom = Zoom::whole(100.0).closer(10.0, 0.5);
        for seconds in [45.0, 50.0, 55.0] {
            assert_eq!(zoom.showing(seconds), zoom, "{seconds}");
        }
        for (seconds, expected) in [(56.0, 55.0), (20.0, 19.0), (0.2, 0.0), (99.9, 90.0)] {
            let shown = zoom.showing(seconds);
            assert_eq!(shown.from(), expected, "{seconds}");
            assert!(shown.shows(seconds), "{seconds}");
        }
    }

    #[test]
    fn a_button_zooms_around_the_playhead_or_around_the_middle_when_it_is_out_of_sight() {
        let zoom = Zoom::whole(100.0).closer(10.0, 0.5);
        assert_eq!(seen(zoom.closer_to(46.0, 2.0)), (45.5, 50.5));
        assert_eq!(seen(zoom.closer_to(20.0, 2.0)), (47.5, 52.5));
    }

    #[test]
    fn the_playhead_is_followed_until_someone_looks_away_from_it() {
        let zoom = Zoom::whole(100.0).closer(10.0, 0.5);
        assert_eq!(zoom.following(54.0, 54.5), zoom);
        assert_eq!(zoom.following(55.0, 55.5), zoom.showing(55.5));
        assert_eq!(zoom.following(20.0, 20.5), zoom);
    }

    #[test]
    fn a_moment_out_of_sight_has_no_place_on_the_bar() {
        let zoom = Zoom::whole(100.0).closer(10.0, 0.5);
        assert_eq!((zoom.share_of(40.0), zoom.share_of(60.0)), (-0.5, 1.5));
        assert!(!zoom.shows(40.0) && !zoom.shows(60.0));
        assert_eq!(Zoom::whole(100.0).share_of(130.0), 1.0);
    }

    #[test]
    fn the_exact_duration_keeps_the_part_that_is_shown() {
        assert_eq!(Zoom::whole(60.0).fitted(60.4), Zoom::whole(60.4));
        let zoom = Zoom::whole(100.0).closer(10.0, 0.5);
        assert_eq!(seen(zoom.fitted(99.0)), (45.0, 55.0));
        assert_eq!(seen(zoom.fitted(50.0)), (40.0, 50.0));
        assert_eq!(zoom.fitted(8.0), Zoom::whole(8.0));
    }
}

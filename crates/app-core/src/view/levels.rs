use std::time::{Duration, Instant};

use crate::view::format::{SILENT_DB, decibels};

const RELEASE_DB_PER_S: f64 = 26.0;
const HOLD: Duration = Duration::from_millis(1200);
const HOLD_FALL_DB_PER_S: f64 = 14.0;
const TEXT_EVERY: Duration = Duration::from_millis(120);
const IDLE_AFTER: Duration = Duration::from_millis(600);
const LONGEST_STEP_SECS: f64 = 0.5;
const SPOKEN_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meter {
    display_db: f64,
    peak_db: f64,
    peak_until: Option<Instant>,
    shown_db: f64,
    shown_at: Option<Instant>,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            display_db: f64::NEG_INFINITY,
            peak_db: f64::NEG_INFINITY,
            peak_until: None,
            shown_db: f64::NEG_INFINITY,
            shown_at: None,
        }
    }
}

impl Meter {
    pub fn fill(&self) -> f64 {
        position(self.display_db)
    }

    pub fn hold(&self) -> f64 {
        position(self.peak_db)
    }

    pub fn shown_db(&self) -> f64 {
        self.shown_db
    }

    fn step(&mut self, target_db: f64, now: Instant, elapsed_secs: f64, animated: bool) {
        self.display_db = if animated {
            target_db.max(self.display_db - RELEASE_DB_PER_S * elapsed_secs)
        } else {
            target_db
        };
        if self.display_db >= self.peak_db {
            self.peak_db = self.display_db;
            self.peak_until = Some(now + HOLD);
        } else if self.peak_until.is_none_or(|until| now > until) {
            self.peak_db = self
                .display_db
                .max(self.peak_db - HOLD_FALL_DB_PER_S * elapsed_secs);
        }
        let due = self
            .shown_at
            .is_none_or(|shown_at| now.duration_since(shown_at) >= TEXT_EVERY);
        if !animated || due {
            self.shown_at = Some(now);
            self.shown_db = self.peak_db;
        }
    }
}

// How much of a meter a level fills, without the slower fall of `Meter`.
pub fn share_of_a_meter(level: f32) -> f64 {
    position(decibels(f64::from(level)))
}

fn position(db: f64) -> f64 {
    if db.is_finite() {
        (db.clamp(SILENT_DB, 0.0) - SILENT_DB) / -SILENT_DB
    } else {
        0.0
    }
}

#[derive(Debug, Default)]
pub struct Meters {
    meters: Vec<Meter>,
    targets_db: Vec<f64>,
    last_frame: Option<Instant>,
    last_levels: Option<Instant>,
}

impl Meters {
    pub fn resize(&mut self, count: usize) {
        self.meters.resize_with(count, Meter::default);
    }

    pub fn all(&self) -> &[Meter] {
        &self.meters
    }

    pub fn push(&mut self, levels: &[f32], now: Instant) {
        self.targets_db = levels
            .iter()
            .map(|level| decibels(f64::from(*level)))
            .collect();
        self.last_levels = Some(now);
    }

    pub fn clear(&mut self) {
        self.targets_db.clear();
    }

    pub fn draw(&mut self, now: Instant, animated: bool) -> bool {
        let elapsed_secs = self
            .last_frame
            .map_or(0.0, |last| now.duration_since(last).as_secs_f64())
            .min(LONGEST_STEP_SECS);
        self.last_frame = Some(now);
        if !animated && self.targets_db.is_empty() {
            self.meters.fill(Meter::default());
            return false;
        }
        for (index, meter) in self.meters.iter_mut().enumerate() {
            let target_db = self.targets_db.get(index).copied();
            let target_db = target_db.unwrap_or(f64::NEG_INFINITY);
            meter.step(target_db, now, elapsed_secs, animated);
        }
        let receiving = self
            .last_levels
            .is_some_and(|last| now.duration_since(last) < IDLE_AFTER);
        receiving
            || self
                .meters
                .iter()
                .any(|meter| meter.fill() > 0.0 || meter.hold() > 0.0)
    }
}

// A screen reader reads a value again at each change: it gets a slower copy.
#[derive(Debug, Default)]
pub struct SpokenPace(Option<Instant>);

impl SpokenPace {
    pub fn due(&mut self, now: Instant) -> bool {
        let due = self
            .0
            .is_none_or(|spoken_at| now.duration_since(spoken_at) >= SPOKEN_EVERY);
        if due {
            self.0 = Some(now);
        }
        due
    }

    pub fn hurry(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF_DB: f64 = -6.020_599_913_279_624;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    fn meters_at(level: f32, start: Instant) -> Meters {
        let mut meters = Meters::default();
        meters.resize(1);
        meters.push(&[level], start);
        meters.draw(start, true);
        meters
    }

    #[test]
    fn a_meter_rises_at_once_and_falls_steadily() {
        let start = Instant::now();
        let mut meters = meters_at(1.0, start);
        assert_eq!(meters.all()[0].fill(), 1.0);
        meters.clear();
        meters.draw(after(start, 100), true);
        assert!(close(meters.all()[0].fill(), (60.0 - 2.6) / 60.0));
        meters.push(&[0.5], after(start, 100));
        meters.draw(after(start, 600), true);
        assert!(close(meters.all()[0].fill(), (60.0 + HALF_DB) / 60.0));
    }

    #[test]
    fn the_peak_holds_then_falls() {
        let start = Instant::now();
        let mut meters = meters_at(1.0, start);
        meters.clear();
        for ms in [400, 800, 1200] {
            meters.draw(after(start, ms), true);
        }
        assert_eq!(meters.all()[0].hold(), 1.0);
        meters.draw(after(start, 1300), true);
        assert!(close(meters.all()[0].hold(), (60.0 - 1.4) / 60.0));
    }

    #[test]
    fn the_value_shown_changes_at_a_readable_pace() {
        let start = Instant::now();
        let mut meters = meters_at(0.5, start);
        meters.push(&[1.0], start);
        meters.draw(after(start, 119), true);
        assert!(close(meters.all()[0].shown_db(), HALF_DB));
        meters.draw(after(start, 120), true);
        assert_eq!(meters.all()[0].shown_db(), 0.0);
    }

    #[test]
    fn without_animation_a_meter_jumps_to_its_level() {
        let start = Instant::now();
        let mut meters = meters_at(1.0, start);
        meters.push(&[0.5], start);
        meters.draw(after(start, 1), false);
        assert!(close(meters.all()[0].fill(), (60.0 + HALF_DB) / 60.0));
        assert_eq!(meters.all()[0].shown_db(), 0.0);
    }

    #[test]
    fn meters_stop_drawing_once_silent_and_at_rest() {
        let start = Instant::now();
        let mut meters = meters_at(0.0, start);
        assert!(meters.draw(after(start, 599), true));
        assert!(!meters.draw(after(start, 600), true));
        meters.push(&[0.5], after(start, 1000));
        assert!(meters.draw(after(start, 5000), true));
    }

    #[test]
    fn a_track_without_a_level_is_silent() {
        let start = Instant::now();
        let mut meters = Meters::default();
        meters.resize(2);
        meters.push(&[1.0], start);
        meters.draw(start, true);
        assert_eq!(meters.all()[1].fill(), 0.0);
        assert_eq!(meters.all()[1].shown_db(), f64::NEG_INFINITY);
    }

    #[test]
    fn a_value_is_said_again_after_two_seconds_or_when_it_is_the_last() {
        let start = Instant::now();
        let mut pace = SpokenPace::default();
        assert!(pace.due(start));
        assert!(!pace.due(after(start, 1999)));
        assert!(pace.due(after(start, 2000)));
        assert!(!pace.due(after(start, 2100)));
        pace.hurry();
        assert!(pace.due(after(start, 2200)));
    }

    #[test]
    fn a_stopped_engine_leaves_nothing_on_a_still_meter() {
        let start = Instant::now();
        let mut meters = meters_at(1.0, start);
        assert!(meters.draw(start, false));
        meters.clear();
        assert!(!meters.draw(after(start, 250), false));
        assert_eq!(meters.all(), [Meter::default()]);
    }
}

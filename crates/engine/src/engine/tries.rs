use std::time::{Duration, Instant};

const STEADY_AFTER: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Tries {
    used: usize,
    back_since: Option<Instant>,
}

impl Tries {
    // A capture that falls again at once was never back: the tries it used are not given back.
    pub(super) fn left<'a>(&mut self, delays: &'a [Duration]) -> &'a [Duration] {
        let back_since = self.back_since.take();
        if back_since.is_none_or(|since| since.elapsed() > STEADY_AFTER) {
            self.used = 0;
        }
        delays.get(self.used..).unwrap_or_default()
    }

    pub(super) fn one_more(&mut self) {
        self.used += 1;
    }

    pub(super) fn is_back(&mut self) {
        self.back_since = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAYS: [Duration; 3] = crate::engine::recovery::RECOVERY_DELAYS;

    fn back_after(tries: &mut Tries, used: usize) {
        (0..used).for_each(|_| tries.one_more());
        tries.is_back();
    }

    #[test]
    fn a_capture_that_keeps_falling_runs_out_of_tries() {
        let mut tries = Tries::default();
        assert_eq!(tries.left(&DELAYS), DELAYS);
        back_after(&mut tries, 1);
        assert_eq!(tries.left(&DELAYS), &DELAYS[1..]);
        back_after(&mut tries, 2);
        assert!(tries.left(&DELAYS).is_empty());
        assert_eq!(tries.left(&DELAYS), DELAYS, "it was said to be stopped");
    }

    #[test]
    fn a_capture_that_held_gets_every_try_again() {
        let mut tries = Tries::default();
        back_after(&mut tries, 3);
        let before = Instant::now().checked_sub(STEADY_AFTER * 2);
        tries.back_since = Some(before.expect("the machine just started"));
        assert_eq!(tries.left(&DELAYS), DELAYS);
    }
}

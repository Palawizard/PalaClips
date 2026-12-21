const LONGEST_SECS: f64 = 4.0;
const CALM: u32 = 60;

#[derive(Debug, Default)]
pub struct Damage {
    total: u32,
    from_secs: Option<f64>,
    lasted_secs: f64,
    readable: u32,
}

impl Damage {
    pub fn unreadable(&mut self, at_secs: Option<f64>) -> bool {
        self.total += 1;
        self.readable = 0;
        if let Some(at) = at_secs {
            self.lasted_secs = at - *self.from_secs.get_or_insert(at);
        }
        self.total == 1
    }

    pub fn readable(&mut self, count: usize) -> Option<u32> {
        if count > 0 {
            self.from_secs = None;
            self.lasted_secs = 0.0;
        }
        self.readable = self.readable.saturating_add(count as u32);
        if self.readable < CALM {
            return None;
        }
        self.forget()
    }

    pub fn forget(&mut self) -> Option<u32> {
        let total = std::mem::take(self).total;
        (total > 0).then_some(total)
    }

    pub fn too_long(&self) -> bool {
        self.lasted_secs >= LONGEST_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_lost_piece_by_piece_makes_a_single_damaged_part() {
        let mut damage = Damage::default();
        assert!(damage.unreadable(Some(0.0)));
        for second in 1..240 {
            assert_eq!(damage.readable(1), None);
            assert!(!damage.unreadable(Some(f64::from(second))));
            assert!(!damage.too_long());
        }
        assert_eq!(damage.readable(CALM as usize - 1), None);
        assert_eq!(damage.readable(1), Some(240));
        assert_eq!(damage.readable(CALM as usize), None);
        assert!(damage.unreadable(None));
    }

    #[test]
    fn a_damaged_part_is_too_long_after_the_same_time_at_every_frame_rate() {
        for rate in [30, 60, 240] {
            let mut damage = Damage::default();
            let lost = (0..)
                .take_while(|image| {
                    damage.unreadable(Some(f64::from(*image) / f64::from(rate)));
                    !damage.too_long()
                })
                .count();
            assert_eq!(lost, 4 * rate as usize, "{rate}");
            assert!(damage.forget().is_some());
            assert!(!damage.too_long());
        }
    }

    #[test]
    fn a_damaged_part_without_any_date_is_never_too_long() {
        let mut damage = Damage::default();
        for _ in 0..10_000 {
            damage.unreadable(None);
        }
        assert!(!damage.too_long());
    }
}

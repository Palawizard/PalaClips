const MOST_IN_A_ROW: u32 = 120;
const CALM_IMAGES: u32 = 60;

#[derive(Debug, Default)]
pub struct Damage {
    total: u32,
    in_a_row: u32,
    readable: u32,
}

impl Damage {
    pub fn unreadable(&mut self) -> bool {
        self.total += 1;
        self.in_a_row += 1;
        self.readable = 0;
        self.total == 1
    }

    pub fn readable(&mut self, images: usize) -> Option<u32> {
        self.in_a_row = 0;
        self.readable = self.readable.saturating_add(images as u32);
        if self.readable < CALM_IMAGES {
            return None;
        }
        self.forget()
    }

    pub fn forget(&mut self) -> Option<u32> {
        let total = std::mem::take(self).total;
        (total > 0).then_some(total)
    }

    pub fn too_long(&self) -> bool {
        self.in_a_row >= MOST_IN_A_ROW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_lost_one_at_a_time_make_a_single_damaged_part() {
        let mut damage = Damage::default();
        assert!(damage.unreadable());
        for _ in 1..MOST_IN_A_ROW * 2 {
            assert_eq!(damage.readable(1), None);
            assert!(!damage.unreadable());
            assert!(!damage.too_long());
        }
        assert_eq!(damage.readable(CALM_IMAGES as usize - 1), None);
        assert_eq!(damage.readable(1), Some(MOST_IN_A_ROW * 2));
        assert_eq!(damage.readable(CALM_IMAGES as usize), None);
        assert!(damage.unreadable());
    }

    #[test]
    fn only_images_lost_in_a_row_are_too_many() {
        let mut damage = Damage::default();
        for _ in 1..MOST_IN_A_ROW {
            damage.unreadable();
        }
        assert!(!damage.too_long());
        damage.unreadable();
        assert!(damage.too_long());
        assert_eq!(damage.forget(), Some(MOST_IN_A_ROW));
        assert!(!damage.too_long());
        assert_eq!(damage.forget(), None);
    }
}

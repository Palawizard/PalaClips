use std::collections::HashMap;

// A refusal that stayed on screen for less than that was not read.
const READING_MS: u64 = 3_000;

// What was typed in the fields of a list and refused, until it is typed again.
#[derive(Debug)]
pub struct Refusals<T> {
    refused: HashMap<String, T>,
    last: Option<(String, u64)>,
}

impl<T> Default for Refusals<T> {
    fn default() -> Self {
        Self {
            refused: HashMap::new(),
            last: None,
        }
    }
}

impl<T> Refusals<T> {
    // A field that is left gives again what was refused: it has been there to read since the first time.
    pub fn refuse(&mut self, key: &str, refused: T, now_ms: u64) {
        let known = self.refused.insert(key.to_owned(), refused).is_some();
        if !known {
            self.last = Some((key.to_owned(), now_ms));
        }
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        self.refused.get(key)
    }

    pub fn forget(&mut self, key: &str) -> bool {
        self.refused.remove(key).is_some()
    }

    pub fn keep_only(&mut self, still: impl Fn(&str, &T) -> bool) {
        self.refused.retain(|key, refused| still(key, refused));
    }

    // Leaving the page takes the focus from a field: its refusal comes too late to be read there.
    pub fn take_unread(&mut self, now_ms: u64) -> Option<&T> {
        let (key, since_ms) = self.last.take()?;
        let refused = self.refused.get(&key)?;
        (now_ms.saturating_sub(since_ms) < READING_MS).then_some(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_stays_under_its_field_until_it_is_typed_again() {
        let mut refusals = Refusals::default();
        refusals.refuse("a", 1, 0);
        refusals.refuse("b", 2, 0);
        assert_eq!((refusals.get("a"), refusals.get("b")), (Some(&1), Some(&2)));
        assert!(refusals.forget("a"));
        assert!(!refusals.forget("a"));
        refusals.keep_only(|key, refused| (key, *refused) != ("b", 2));
        assert_eq!(refusals.get("b"), None);
        assert_eq!(refusals.take_unread(0), None, "nothing is refused any more");
    }

    #[test]
    fn a_refusal_is_told_again_only_when_nobody_had_time_to_read_it() {
        let told = |shown_for_ms: u64| {
            let mut refusals = Refusals::default();
            refusals.refuse("a", 1, 500);
            let told = refusals.take_unread(500 + shown_for_ms).copied();
            assert_eq!(refusals.take_unread(500 + shown_for_ms), None, "told once");
            told
        };
        let mut refusals = Refusals::default();
        refusals.refuse("a", 1, 0);
        refusals.refuse("a", 1, 3_000);
        assert_eq!(refusals.take_unread(3_000), None, "read before it was left");
        assert_eq!(told(0), Some(1));
        assert_eq!(told(2_999), Some(1));
        assert_eq!(told(3_000), None);
    }
}

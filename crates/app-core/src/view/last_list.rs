use palaclips_engine::events::Localized;

#[derive(Debug)]
pub struct LastList<T> {
    last: Option<Vec<T>>,
    error: Option<Localized>,
}

impl<T> Default for LastList<T> {
    fn default() -> Self {
        Self::unread()
    }
}

impl<T> LastList<T> {
    pub const fn unread() -> Self {
        Self {
            last: None,
            error: None,
        }
    }

    pub fn answered(&mut self, answer: Result<Vec<T>, Localized>) {
        match answer {
            Ok(items) => {
                self.last = Some(items);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn items(&self) -> &[T] {
        self.last.as_deref().unwrap_or_default()
    }

    // An unknown list is not an empty one: nothing can be said to be missing from it.
    pub fn is_known(&self) -> bool {
        self.last.is_some()
    }

    pub fn error(&self) -> Option<&Localized> {
        self.error.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_keeps_the_last_list_and_the_next_answer_ends_it() {
        let mut list = LastList::default();
        assert!(!list.is_known());
        list.answered(Err(Localized::new("internal_error")));
        assert!(!list.is_known() && list.error().is_some());
        list.answered(Ok(vec![1, 2]));
        assert!(list.is_known() && list.error().is_none());
        list.answered(Err(Localized::new("internal_error")));
        assert_eq!(list.items(), [1, 2]);
        assert!(list.error().is_some());
        list.answered(Ok(Vec::new()));
        assert!(list.is_known() && list.items().is_empty());
    }
}

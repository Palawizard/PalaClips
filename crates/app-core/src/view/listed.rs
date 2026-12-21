use palaclips_engine::events::Localized;

// What was last read from Windows, and why the newest reading failed.
#[derive(Debug)]
pub struct Listed<T> {
    last: Option<Vec<T>>,
    error: Option<Localized>,
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Self {
            last: None,
            error: None,
        }
    }
}

impl<T> Listed<T> {
    pub fn answered(&mut self, answer: Result<Vec<T>, Localized>) {
        match answer {
            Ok(list) => {
                self.last = Some(list);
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
        let mut listed = Listed::default();
        assert!(!listed.is_known());
        listed.answered(Err(Localized::new("internal_error")));
        assert!(!listed.is_known() && listed.error().is_some());
        listed.answered(Ok(vec![1, 2]));
        assert!(listed.is_known() && listed.error().is_none());
        listed.answered(Err(Localized::new("internal_error")));
        assert_eq!(listed.items(), [1, 2]);
        assert!(listed.error().is_some());
        listed.answered(Ok(Vec::new()));
        assert!(listed.is_known() && listed.items().is_empty());
    }
}

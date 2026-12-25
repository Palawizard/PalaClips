use crate::i18n::{Language, text};

// One of the answers of a list, with the words that show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer<T> {
    pub value: T,
    pub text: String,
    pub disabled: bool,
}

impl<T> Offer<T> {
    pub fn new(value: T, text: String) -> Self {
        Self {
            value,
            text,
            disabled: false,
        }
    }
}

// A value written in the settings file, or typed beside the list, is one of its answers too.
pub(crate) fn with_current<T: Copy + PartialOrd>(known: &[T], current: T) -> Vec<T> {
    let mut values = known.to_vec();
    if !values.contains(&current) {
        let place = values.iter().take_while(|value| **value < current).count();
        values.insert(place, current);
    }
    values
}

pub fn named<T: Copy>(
    language: Language,
    known: &[T],
    key: impl Fn(T) -> &'static str,
) -> Vec<Offer<T>> {
    let offers = known.iter();
    let offers = offers.map(|value| Offer::new(*value, text(language, key(*value))));
    offers.collect()
}

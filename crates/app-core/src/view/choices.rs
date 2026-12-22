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

pub fn named<T: Copy>(
    language: Language,
    known: &[T],
    key: impl Fn(T) -> &'static str,
) -> Vec<Offer<T>> {
    let offers = known.iter();
    let offers = offers.map(|value| Offer::new(*value, text(language, key(*value))));
    offers.collect()
}

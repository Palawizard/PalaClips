use crate::i18n::{Language, text};
use crate::view::drafts::file_name;
use crate::view::gallery::counted;

// The clips that Windows would delete without the recycle bin, until someone says yes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Deletion {
    paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionText {
    pub title: String,
    pub body: String,
    pub warning: String,
}

impl Deletion {
    pub fn add(&mut self, paths: Vec<String>) {
        let new = paths.into_iter().filter(|path| !self.paths.contains(path));
        let new: Vec<String> = new.collect();
        self.paths.extend(new);
    }

    pub fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.paths)
    }

    // None when there is nothing to ask.
    pub fn text(&self, language: Language) -> Option<DeletionText> {
        let body = match self.paths.as_slice() {
            [] => return None,
            [only] => file_name(only).to_owned(),
            _ => String::new(),
        };
        Some(DeletionText {
            title: counted(language, "gallery.deleteAsk", self.paths.len()),
            body,
            warning: text(language, "gallery.deleteHelp"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(paths: &[&str]) -> Deletion {
        let mut deletion = Deletion::default();
        deletion.add(paths.iter().map(|path| (*path).to_owned()).collect());
        deletion
    }

    #[test]
    fn the_question_names_a_single_clip_and_counts_several() {
        assert_eq!(Deletion::default().text(Language::En), None);
        let one = asked(&["C:/clips/a.mp4"]).text(Language::En).expect("one");
        assert_eq!(one.title, "Permanently delete this clip?");
        assert_eq!(one.body, "a.mp4");
        let two = asked(&["C:/clips/a.mp4", "C:/clips/b.mp4"]);
        let two = two.text(Language::En).expect("two");
        assert_eq!(two.title, "Permanently delete 2 clips?");
        assert_eq!(two.body, "");
    }

    #[test]
    fn a_clip_refused_twice_is_asked_about_once() {
        let mut deletion = asked(&["a", "b"]);
        deletion.add(vec!["b".into(), "c".into()]);
        assert_eq!(deletion.take(), ["a", "b", "c"]);
        assert_eq!(deletion, Deletion::default());
    }
}

use crate::i18n::{Language, text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuitText {
    pub title: String,
    pub body: String,
    pub stay: String,
}

impl QuitText {
    pub fn new(language: Language, recording: bool, files: bool) -> Option<Self> {
        let said = |key| text(language, key);
        let (title, stay) = match (recording, files) {
            (true, _) => ("quit.title", "quit.stay"),
            (false, true) => ("quit.filesTitle", "quit.filesStay"),
            (false, false) => return None,
        };
        let body = match (recording, files) {
            (true, true) => format!("{} {}", said("quit.body"), said("quit.filesToo")),
            (true, false) => said("quit.body"),
            _ => said("quit.filesBody"),
        };
        Some(Self {
            title: said(title),
            body,
            stay: said(stay),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_everything_that_quitting_stops() {
        let asked = |recording, files| QuitText::new(Language::Fr, recording, files);
        assert_eq!(asked(false, false), None);
        let recording = asked(true, false).expect("asked");
        assert_eq!(recording.title, "Un enregistrement est en cours");
        let files = asked(false, true).expect("asked");
        assert_eq!(files.title, "Des vidéos ne sont pas terminées");
        assert_ne!(files.stay, recording.stay);
        let both = asked(true, true).expect("asked");
        assert_eq!(both.title, recording.title);
        assert!(both.body.starts_with(&recording.body));
        assert!(both.body.len() > recording.body.len());
    }
}

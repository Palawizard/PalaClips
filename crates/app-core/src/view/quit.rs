use crate::i18n::{Language, text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuitText {
    pub title: String,
    pub body: String,
    pub stay: String,
}

// What quitting would stop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stops {
    pub recording: bool,
    pub clip: bool,
    pub files: bool,
}

impl QuitText {
    pub fn new(language: Language, stops: Stops) -> Option<Self> {
        let Stops {
            recording,
            clip,
            files,
        } = stops;
        let (title, body, stay) = if recording {
            ("quit.title", "quit.body", "quit.stay")
        } else if clip {
            ("quit.clipTitle", "quit.clipBody", "quit.clipStay")
        } else if files {
            ("quit.filesTitle", "quit.filesBody", "quit.filesStay")
        } else {
            return None;
        };
        let clip_too = (recording && clip).then_some("quit.clipToo");
        let files_too = ((recording || clip) && files).then_some("quit.filesToo");
        let body = [Some(body), clip_too, files_too].into_iter().flatten();
        let body: Vec<String> = body.map(|key| text(language, key)).collect();
        Some(Self {
            title: text(language, title),
            body: body.join(" "),
            stay: text(language, stay),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_everything_that_quitting_stops() {
        let asked = |recording, clip, files| {
            let stops = Stops {
                recording,
                clip,
                files,
            };
            QuitText::new(Language::Fr, stops)
        };
        assert_eq!(asked(false, false, false), None);
        let recording = asked(true, false, false).expect("asked");
        assert_eq!(recording.title, "Un enregistrement est en cours");
        let clip = asked(false, true, false).expect("asked");
        assert_eq!(clip.title, "Un clip est en cours");
        let files = asked(false, false, true).expect("asked");
        assert_eq!(files.title, "Des vidéos ne sont pas terminées");
        let said = |found: Option<QuitText>, first: &QuitText, also: &[&str]| {
            let found = found.expect("asked");
            assert_eq!((&found.title, &found.stay), (&first.title, &first.stay));
            let mut body = first.body.clone();
            for more in also {
                body = format!("{body} {more}");
            }
            assert_eq!(found.body, body);
        };
        let clip_too = "Le clip en cours s'arrête aussi.";
        let files_too = "L'export, l'assemblage ou la compression en cours s'arrête aussi.";
        said(asked(true, true, false), &recording, &[clip_too]);
        said(asked(true, false, true), &recording, &[files_too]);
        said(asked(true, true, true), &recording, &[clip_too, files_too]);
        said(asked(false, true, true), &clip, &[files_too]);
    }
}

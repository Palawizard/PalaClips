use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use palaclips_engine::events::Localized;

use crate::export::ExportFinished;
use crate::i18n::{Language, phrase, text};
use crate::view::drafts::file_name;
use crate::view::format::percent;
use crate::view::work::{WorkLine, said_together, text_if};

#[derive(Debug, Default)]
pub struct Export {
    pub running: bool,
    // Read by the thread that starts the export too: the clip may be closed before its number is known.
    pub cancelled: Arc<AtomicBool>,
    pub id: Option<u32>,
    // An export may end before the page has learnt its number.
    early: Vec<ExportFinished>,
    pub progress: f64,
    pub path: Option<String>,
    pub replaced: bool,
    pub stopped: bool,
    pub error: Option<Localized>,
    // Of the buttons beside the result: it goes once one of them works.
    pub button_error: Option<Localized>,
    pub warnings: Vec<Localized>,
    pub copied: bool,
}

impl Export {
    pub fn started() -> Self {
        Self {
            running: true,
            ..Self::default()
        }
    }

    // Gives back the errors of the exports of other clips that ended in the meantime.
    pub fn numbered(&mut self, id: u32) -> Vec<Localized> {
        self.id = Some(id);
        let early = std::mem::take(&mut self.early);
        let (own, others): (Vec<_>, Vec<_>) = early.into_iter().partition(|ended| ended.id == id);
        if let Some(finished) = own.into_iter().next() {
            self.finish(finished);
        }
        troubles(others)
    }

    // Gives back the errors of the exports of other clips: none of them was this one.
    pub fn refused(&mut self, error: Localized) -> Vec<Localized> {
        let early = std::mem::take(&mut self.early);
        *self = Self {
            error: Some(error),
            ..Self::default()
        };
        troubles(early)
    }

    pub fn may_be(&self, id: u32) -> bool {
        self.running && self.id.is_none_or(|own| own == id)
    }

    pub fn ended(&mut self, finished: ExportFinished) {
        if self.id.is_some() {
            self.finish(finished);
        } else {
            self.early.push(finished);
        }
    }

    pub fn line(&self, language: Language) -> WorkLine {
        let key = if self.replaced {
            "export.replaced"
        } else {
            "export.done"
        };
        let result = |path: &String| phrase(language, key, &[("name", file_name(path).into())]);
        WorkLine {
            label: text(language, "export.progress"),
            running: self.running,
            waits: false,
            done: self.progress,
            percent: percent(language, self.progress * 100.0, 0),
            result: self.path.as_ref().map(result).unwrap_or_default(),
            shows_file: true,
            stopped: text_if(self.stopped, language, "export.cancelled"),
            trouble: said_together(
                language,
                self.error
                    .iter()
                    .chain(&self.warnings)
                    .chain(&self.button_error),
            ),
        }
    }

    fn finish(&mut self, finished: ExportFinished) {
        *self = Self {
            error: finished.failure().cloned(),
            replaced: finished.replaced,
            stopped: finished.was_cancelled(),
            path: finished.path,
            warnings: finished.warnings,
            ..Self::default()
        };
    }
}

fn troubles(ended: Vec<ExportFinished>) -> Vec<Localized> {
    let ended = ended.into_iter();
    ended.flat_map(ExportFinished::trouble).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(id: u32, error: Option<&'static str>) -> ExportFinished {
        ExportFinished {
            id,
            source: String::new(),
            path: error.is_none().then(|| "extrait.mp4".into()),
            replaced: false,
            error: error.map(Localized::new),
            warnings: Vec::new(),
        }
    }

    fn codes(errors: &[Localized]) -> Vec<&'static str> {
        errors.iter().map(|error| error.code).collect()
    }

    #[test]
    fn an_export_that_ends_before_its_number_is_known_is_not_lost() {
        let mut export = Export::started();
        assert!(export.may_be(5));
        export.ended(finished(5, None));
        assert!(export.running, "it may be the export of another clip");
        assert_eq!(codes(&export.numbered(5)), [""; 0]);
        assert!(!export.running);
        assert_eq!(export.path.as_deref(), Some("extrait.mp4"));
    }

    #[test]
    fn a_failure_of_another_export_is_given_back_once_the_number_is_known() {
        let mut export = Export::started();
        export.ended(finished(3, Some("disk_full")));
        export.ended(finished(4, Some("export_cancelled")));
        assert_eq!(codes(&export.numbered(5)), ["disk_full"]);
        assert!(export.running && export.error.is_none());
        assert!(export.may_be(5) && !export.may_be(3));
    }

    #[test]
    fn an_export_that_does_not_start_shows_its_own_error_only() {
        let mut export = Export::started();
        export.ended(finished(3, Some("disk_full")));
        let others = export.refused(Localized::new("file_missing"));
        assert_eq!(codes(&others), ["disk_full"]);
        assert!(!export.running);
        assert_eq!(export.error, Some(Localized::new("file_missing")));
    }

    #[test]
    fn a_cancelled_export_says_so_without_an_error() {
        let mut export = Export::started();
        export.numbered(7);
        export.ended(finished(7, Some("export_cancelled")));
        assert!(!export.running && !export.may_be(7));
        assert!(export.stopped && export.error.is_none());
        assert!(!Export::started().stopped);
        let line = export.line(Language::Fr);
        assert_eq!(line.stopped, "Export annulé.");
        assert_eq!((line.result, line.trouble), Default::default());
    }

    #[test]
    fn the_line_of_an_export_says_how_far_it_is_then_what_it_made() {
        let mut export = Export::started();
        export.numbered(7);
        export.progress = 0.5;
        let line = export.line(Language::En);
        assert!(line.running && !line.waits && line.result.is_empty());
        assert_eq!((line.done, line.percent.as_str()), (0.5, "50%"));
        let made = |replaced: bool| {
            let mut export = Export::started();
            export.numbered(7);
            export.ended(ExportFinished {
                replaced,
                path: Some(r"C:\Clips\a.mp4".into()),
                warnings: vec![Localized::new("export_shorter").with("seconds", 2)],
                ..finished(7, None)
            });
            export.line(Language::Fr)
        };
        let line = made(false);
        assert_eq!(line.result, "Exporté : a.mp4");
        assert!(line.shows_file && line.trouble.starts_with("L'extrait est plus court"));
        assert_eq!(made(true).result, "Original remplacé : a.mp4");
    }
}

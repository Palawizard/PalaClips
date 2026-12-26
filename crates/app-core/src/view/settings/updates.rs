use serde_json::json;

use crate::i18n::{Language, phrase, text};
use crate::updates::AvailableUpdate;
use crate::view::format::percent;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Idle,
    Checking,
    Downloading {
        received: u64,
        total: Option<u64>,
    },
    Installing,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateState {
    pub checked: bool,
    pub step: Step,
    pub available: Option<AvailableUpdate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub done: f32,
    pub percent: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateRow {
    pub help: String,
    pub button: String,
    pub installs: bool,
    pub busy: bool,
    pub progress: Option<Progress>,
    pub notes: Option<String>,
}

impl UpdateRow {
    pub fn new(language: Language, current: &str, state: &UpdateState) -> Self {
        let named = |key, version: Option<&str>| {
            let named = [("current", json!(current)), ("version", json!(version))];
            phrase(language, key, &named)
        };
        let available = state.available.as_ref();
        let help = match available {
            Some(update) => named("settings.general.updateAvailable", Some(&update.version)),
            None if state.checked => named("settings.general.upToDate", None),
            None => named("settings.general.version", None),
        };
        let button = match (state.step, available) {
            (Step::Downloading { .. } | Step::Installing, _) => "settings.general.updateInstalling",
            (_, Some(_)) => "settings.general.updateInstall",
            (_, None) => "settings.general.updateCheck",
        };
        let notes = available.and_then(|update| update.notes.as_deref());
        Self {
            help,
            button: text(language, button),
            installs: available.is_some(),
            busy: state.step != Step::Idle,
            progress: progress(language, state.step),
            notes: notes.map(|notes| notes_in(language, notes)),
        }
    }
}

fn progress(language: Language, step: Step) -> Option<Progress> {
    let Step::Downloading { received, total } = step else {
        return None;
    };
    let total = total.filter(|total| *total > 0)?;
    let done = received.min(total) as f64 / total as f64;
    Some(Progress {
        done: done as f32,
        percent: percent(language, (done * 100.0).floor(), 0),
    })
}

// The notes hold a French and an English part, each under its name.
fn notes_in(language: Language, notes: &str) -> String {
    let name = match language {
        Language::Fr => text(language, "settings.general.languages.fr"),
        Language::En | Language::Es | Language::ZhCn => {
            text(language, "settings.general.languages.en")
        }
    };
    let notes = notes.replace("\r\n", "\n");
    let mut parts = notes.split("\n## ").map(|part| {
        let part = part.strip_prefix("## ").unwrap_or(part);
        part.split_once('\n').unwrap_or((part, ""))
    });
    let mine = parts.find(|(title, _)| title.trim() == name);
    let shown = mine.map_or(notes.as_str(), |(_, body)| body);
    shown.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str =
        "## Français\r\n\r\n- Galerie\r\n\r\n### Son\r\n- Mix\r\n\r\n## English\r\n\r\n- Gallery";

    fn state(step: Step, available: bool) -> UpdateState {
        UpdateState {
            checked: true,
            step,
            available: available.then(|| AvailableUpdate::new("2.1.0", Some(NOTES))),
        }
    }

    fn row(state: &UpdateState) -> UpdateRow {
        UpdateRow::new(Language::Fr, "2.0.0", state)
    }

    #[test]
    fn the_row_says_what_is_known_of_the_versions() {
        let help = |state: &UpdateState| row(state).help;
        assert_eq!(help(&UpdateState::default()), "Version 2.0.0");
        let up_to_date = help(&state(Step::Idle, false));
        assert!(up_to_date.contains("2.0.0") && up_to_date != "Version 2.0.0");
        let available = help(&state(Step::Idle, true));
        assert!(available.contains("2.0.0") && available.contains("2.1.0"));
    }

    #[test]
    fn the_button_checks_then_installs_and_waits_while_something_runs() {
        let shown = |step, available| {
            let row = row(&state(step, available));
            (row.button, row.installs, row.busy)
        };
        let key = |key| text(Language::Fr, key);
        let check = key("settings.general.updateCheck");
        let install = key("settings.general.updateInstall");
        let installing = key("settings.general.updateInstalling");
        let downloading = Step::Downloading {
            received: 0,
            total: None,
        };
        assert_eq!(shown(Step::Idle, false), (check.clone(), false, false));
        assert_eq!(shown(Step::Checking, false), (check, false, true));
        assert_eq!(shown(Step::Idle, true), (install, true, false));
        assert_eq!(shown(downloading, true), (installing.clone(), true, true));
        assert_eq!(shown(Step::Installing, true), (installing, true, true));
    }

    #[test]
    fn the_progress_is_shown_once_the_size_is_known_and_never_too_early() {
        let shown = |received, total| {
            let step = Step::Downloading { received, total };
            let progress = row(&state(step, true)).progress;
            progress.map(|progress| (progress.done, progress.percent.replace('\u{a0}', " ")))
        };
        assert_eq!(shown(10, None), None);
        assert_eq!(shown(0, Some(0)), None);
        assert_eq!(shown(0, Some(8)), Some((0.0, "0 %".into())));
        assert_eq!(shown(999, Some(1000)).expect("shown").1, "99 %");
        assert_eq!(shown(9, Some(8)), Some((1.0, "100 %".into())));
        assert_eq!(row(&state(Step::Installing, true)).progress, None);
    }

    #[test]
    fn the_notes_are_shown_in_the_language_of_the_app() {
        assert_eq!(notes_in(Language::Fr, NOTES), "- Galerie\n\n### Son\n- Mix");
        assert_eq!(notes_in(Language::En, NOTES), "- Gallery");
        assert_eq!(notes_in(Language::Es, NOTES), "- Gallery");
        assert_eq!(notes_in(Language::ZhCn, NOTES), "- Gallery");
        assert_eq!(notes_in(Language::En, "- Only this\n"), "- Only this");
        assert_eq!(row(&state(Step::Idle, false)).notes, None);
    }
}

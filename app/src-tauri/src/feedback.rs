use std::sync::Mutex;
use std::time::Duration;

use palaclips_engine::events::Localized;
use tauri_plugin_notification::NotificationExt;

pub use palaclips_engine::chime::{Sound, play};

use crate::i18n::{self, Language};

// A capture that breaks may end a recording, the replay and a clip within the same second.
pub const ONE_CUT: Duration = Duration::from_secs(1);

const FAILURES: [(&str, &str); 4] = [
    ("recording_failed", "toast.recordingStopped"),
    ("replay_stopped", "toast.replayStopped"),
    ("replay_arm_failed", "toast.replayNotArmed"),
    ("clip_cut_short", "toast.clipCutShort"),
];

#[derive(Debug, Default)]
pub struct Failures(Mutex<Vec<Localized>>);

impl Failures {
    pub fn include(text: &Localized) -> bool {
        FAILURES.iter().any(|(code, _)| text.code == *code)
    }

    pub fn is_first(&self, text: &Localized) -> bool {
        self.0.lock().is_ok_and(|mut waiting| {
            waiting.push(text.clone());
            waiting.len() == 1
        })
    }

    pub fn notice(&self, language: Language) -> Option<(String, String)> {
        let failures = self
            .0
            .lock()
            .map(|mut waiting| std::mem::take(&mut *waiting))
            .ok()?;
        let told: Vec<_> = FAILURES
            .iter()
            .filter_map(|(code, title)| {
                let text = failures.iter().find(|text| text.code == *code)?;
                Some((*title, i18n::render(language, text)))
            })
            .collect();
        let title = i18n::text(language, told.first()?.0);
        let bodies: Vec<_> = told.into_iter().map(|(_, body)| body).collect();
        Some((title, bodies.join("\n")))
    }
}

pub fn toast(app: &tauri::AppHandle, title: &str, body: &str) {
    if let Err(error) = app.notification().builder().title(title).body(body).show() {
        tracing::warn!(%error, "notification non affichée");
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::EngineError;

    use super::*;

    #[test]
    fn one_cut_gives_one_notice_whatever_it_ended() {
        let failures = Failures::default();
        let reason = EngineError::VideoCaptureStopped.localized();
        let first = ["clip_cut_short", "recording_failed", "replay_stopped"].map(|code| {
            let text = Localized::new(code).with("reason", reason.clone());
            assert!(Failures::include(&text));
            failures.is_first(&text)
        });
        assert_eq!(first, [true, false, false]);

        let (title, body) = failures.notice(Language::En).expect("notice");
        assert_eq!(title, "Recording stopped");
        let told: Vec<_> = body.lines().collect();
        assert_eq!(told.len(), 3);
        assert!(told[0].starts_with("Recording stopped: "));
        assert!(told[1].starts_with("The replay stopped: "));
        assert!(told[2].starts_with("Clip stopped early: "));

        assert!(failures.notice(Language::En).is_none());
        let next = Localized::new("replay_stopped").with("reason", reason);
        assert!(failures.is_first(&next), "the next cut has its own");
        let (title, _) = failures.notice(Language::Fr).expect("notice");
        assert_eq!(title, "Replay arrêté");

        let refused = EngineError::NoVideoEncoder.localized();
        failures.is_first(&Localized::new("replay_arm_failed").with("reason", refused));
        let (title, body) = failures.notice(Language::Fr).expect("notice");
        assert_eq!(title, "Replay non armé");
        assert!(body.starts_with("Impossible d'armer le replay : "));
    }

    #[test]
    fn a_capture_that_goes_on_again_sends_no_notice() {
        assert!(!Failures::include(&Localized::new("encoder_reset")));
    }
}

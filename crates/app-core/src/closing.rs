use palaclips_engine::events::EngineState;

use crate::notice::Opens;
use crate::settings::OnClose;
use crate::view::quit::{QuitText, Stops};
use crate::{AppCore, i18n};

impl AppCore {
    pub fn on_close(&self) -> OnClose {
        self.read(|settings| settings.on_close)
    }

    // None when quitting stops nothing that someone started.
    pub fn quit_question(&self) -> Option<QuitText> {
        QuitText::new(self.language(), self.work_to_stop())
    }

    // What the end of the app would cut short, whoever asks for it.
    pub(crate) fn work_to_stop(&self) -> Stops {
        let status = self.status().unwrap_or_default();
        Stops {
            recording: status.state == EngineState::Recording,
            clip: status.clip_ends_at_ms.is_some(),
            files: self.is_writing_files(),
        }
    }

    fn is_writing_files(&self) -> bool {
        let exports = self.exports.lock().is_ok_and(|running| !running.is_empty());
        exports || self.compress_jobs().iter().any(|job| !job.is_finished())
    }

    // Said once, and only counted as said when a notification could say it.
    pub fn tell_it_stays(&self) {
        if self.read(|settings| settings.told_it_stays) || !self.feedback().toast {
            return;
        }
        let body = i18n::text(self.language(), "toast.staysBody");
        if !self.confirm("toast.stays", body, Opens::Status, Vec::new()) {
            return;
        }
        if let Err(error) = self.update(|settings| settings.told_it_stays = true) {
            tracing::warn!(%error, "closing message not remembered");
        }
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::EngineEvent;

    use super::*;
    use crate::compress::JobState;
    use crate::testing::TestApp;

    #[test]
    fn staying_in_the_background_is_told_once() {
        let app = TestApp::with_engine("stays-once");
        app.core.tell_it_stays();
        app.core.tell_it_stays();
        let toasts = app.shell.toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].0, "PalaClips reste actif");
        app.core.reset().expect("reset");
        app.core.tell_it_stays();
        assert_eq!(app.shell.toasts().len(), 1, "a reset does not forget it");
    }

    #[test]
    fn a_message_that_windows_refused_is_told_the_next_time() {
        let app = TestApp::new("stays-refused");
        app.shell.refuse_notices(true);
        app.core.tell_it_stays();
        app.shell.refuse_notices(false);
        app.core.tell_it_stays();
        assert_eq!(app.shell.toasts().len(), 1);
    }

    #[test]
    fn staying_is_told_later_when_confirmations_were_turned_off() {
        let app = TestApp::new("stays-later");
        let set = |on| {
            app.core
                .update(|settings| settings.feedback.toast = on)
                .expect("settings");
        };
        set(false);
        app.core.tell_it_stays();
        assert!(app.shell.toasts().is_empty());
        set(true);
        app.core.tell_it_stays();
        assert_eq!(app.shell.toasts().len(), 1);
    }

    #[test]
    fn quitting_asks_first_when_it_would_stop_a_recording_or_a_video() {
        let app = TestApp::new("quit-asks");
        for (state, asks) in [
            (EngineState::Idle, false),
            (EngineState::ReplayArmed, false),
            (EngineState::Recording, true),
        ] {
            app.receive(EngineEvent::StateChanged { state });
            assert_eq!(app.core.quit_question().is_some(), asks, "{state:?}");
        }
        app.receive(EngineEvent::StateChanged {
            state: EngineState::Idle,
        });
        let asks = || app.core.quit_question().is_some();
        let clip = |ends_in_secs| app.receive(EngineEvent::PostRoll { ends_in_secs });
        clip(Some(10.0));
        assert!(asks());
        clip(None);
        assert!(!asks());
        app.running_export(7);
        assert!(asks());
        app.core.exports.lock().expect("exports").clear();
        assert!(!asks());
        let job = app.held_job("a.mp4", JobState::Queued);
        assert!(asks());
        app.move_job(job.id, JobState::Cancelled);
        assert!(!asks());
    }
}

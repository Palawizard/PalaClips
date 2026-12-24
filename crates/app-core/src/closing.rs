use palaclips_engine::events::EngineState;

use crate::notice::Opens;
use crate::settings::OnClose;
use crate::{AppCore, i18n};

impl AppCore {
    pub fn on_close(&self) -> OnClose {
        self.read(|settings| settings.on_close)
    }

    pub fn asks_before_quitting(&self) -> bool {
        self.state() == EngineState::Recording
    }

    // Said once, and only counted as said when a notification could say it.
    pub fn tell_it_stays(&self) {
        if self.read(|settings| settings.told_it_stays) || !self.feedback().toast {
            return;
        }
        let body = i18n::text(self.language(), "toast.staysBody");
        self.confirm("toast.stays", body, Opens::Status, Vec::new());
        if let Err(error) = self.update(|settings| settings.told_it_stays = true) {
            tracing::warn!(%error, "message de fermeture non retenu");
        }
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::EngineEvent;

    use super::*;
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
    fn only_a_recording_asks_before_quitting() {
        let app = TestApp::new("quit-asks");
        for (state, asks) in [
            (EngineState::Idle, false),
            (EngineState::ReplayArmed, false),
            (EngineState::Recording, true),
        ] {
            app.receive(EngineEvent::StateChanged { state });
            assert_eq!(app.core.asks_before_quitting(), asks, "{state:?}");
        }
    }
}

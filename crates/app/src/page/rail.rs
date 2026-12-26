use palaclips_app_core::view::status::ReplayMark;
use slint::Global;

use super::Page;
use crate::ui::{RailMark, RailState, Shell};

impl Page {
    pub(super) fn show_state(&self) {
        let Ok(status) = self.core.status() else {
            return;
        };
        let mark = ReplayMark::of(&status);
        Shell::get(&self.ui).set_replay(RailState {
            mark: match mark {
                ReplayMark::Disarmed => RailMark::Disarmed,
                ReplayMark::Armed => RailMark::Armed,
                ReplayMark::Recording => RailMark::Recording,
                ReplayMark::Failed => RailMark::Failed,
            },
            word: mark.short_key().into(),
            said: mark.name_key().into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::TestApp;
    use palaclips_app_core::view::destination::View;
    use palaclips_engine::events::{EngineEvent, EngineState, Localized, Severity};
    use slint::language::ColorScheme;
    use slint::private_unstable_api::re_exports::AccessibleRole;

    use super::super::place_of;
    use super::*;
    use crate::testing::{Opened, inside, label, state_changed};
    use crate::ui::{Palette, Place};

    fn failed(code: &'static str) -> EngineEvent {
        EngineEvent::Alert {
            severity: Severity::Error,
            text: Localized::new(code).with("reason", "x"),
            message: String::new(),
        }
    }

    fn marks() -> [(EngineEvent, RailMark, &'static str); 6] {
        let error = "Replay arrêté sur erreur";
        [
            (
                state_changed(EngineState::Recording),
                RailMark::Recording,
                "Enregistrement en cours",
            ),
            (
                state_changed(EngineState::ReplayArmed),
                RailMark::Armed,
                "Replay armé",
            ),
            (
                state_changed(EngineState::Idle),
                RailMark::Disarmed,
                "Replay désarmé",
            ),
            (failed("replay_arm_failed"), RailMark::Failed, error),
            (
                state_changed(EngineState::ReplayArmed),
                RailMark::Armed,
                "Replay armé",
            ),
            (
                state_changed(EngineState::Idle),
                RailMark::Disarmed,
                "Replay désarmé",
            ),
        ]
    }

    fn happens(app: &TestApp, opened: &Opened, event: EngineEvent) {
        app.receive(event.clone());
        opened.receive(event);
    }

    fn says(opened: &Opened, said: &str) -> usize {
        let texts = opened.items(AccessibleRole::Text).into_iter();
        texts.filter(|item| label(item) == said).count()
    }

    #[test]
    fn every_page_of_the_rail_shows_the_state_of_the_replay() {
        let app = TestApp::new("rail-state");
        let opened = Opened::at(&app, Place::Gallery);
        let shell = Shell::get(opened.page.ui());
        for view in View::ALL.into_iter().filter(|view| *view != View::Status) {
            shell.invoke_open_view(place_of(view));
            for (event, mark, said) in marks() {
                happens(&app, &opened, event);
                assert_eq!(shell.get_replay().mark, mark);
                let word = shell.get_replay().word;
                assert_eq!(word, format!("nav.{mark:?}").to_lowercase());
                assert_eq!(says(&opened, said), 1, "{view:?} {mark:?}");
            }
        }
    }

    #[test]
    fn a_replay_that_breaks_is_not_shown_as_disarmed() {
        let app = TestApp::new("rail-state-broken");
        let opened = Opened::at(&app, Place::Gallery);
        let shell = Shell::get(opened.page.ui());
        happens(&app, &opened, state_changed(EngineState::ReplayArmed));
        happens(&app, &opened, failed("replay_stopped"));
        happens(&app, &opened, state_changed(EngineState::Idle));
        assert_eq!(shell.get_replay().mark, RailMark::Failed);
        let code = "replay_stopped";
        happens(&app, &opened, EngineEvent::AlertCleared { code });
        assert_eq!(shell.get_replay().mark, RailMark::Disarmed);
    }

    #[test]
    fn a_window_opened_while_the_replay_is_armed_shows_it() {
        let app = TestApp::new("rail-state-opened");
        app.receive(state_changed(EngineState::ReplayArmed));
        let opened = Opened::at(&app, Place::Gallery);
        assert_eq!(says(&opened, "Replay armé"), 1);
    }

    #[test]
    fn a_window_opened_after_a_failure_shows_it() {
        let app = TestApp::new("rail-state-opened-broken");
        app.receive(failed("replay_arm_failed"));
        let opened = Opened::at(&app, Place::Gallery);
        assert_eq!(says(&opened, "Replay arrêté sur erreur"), 1);
    }

    #[test]
    fn each_state_has_its_own_dot_in_both_themes() {
        const WIDTH: u32 = 900;
        let app = TestApp::new("rail-state-dots");
        let opened = Opened::at(&app, Place::Gallery);
        opened.resize(WIDTH, 600);
        for scheme in [ColorScheme::Dark, ColorScheme::Light] {
            Palette::get(opened.page.ui()).set_color_scheme(scheme);
            let mut seen = Vec::new();
            for (event, mark, said) in marks().into_iter().take(4) {
                happens(&app, &opened, event);
                let pixels = opened.screen.after(1000);
                let state = opened.item(AccessibleRole::Text, said);
                let (across, top) = inside(&state, 0.5, 0.0);
                let at =
                    |across: f32| pixels[(top as usize + 6) * WIDTH as usize + across as usize];
                let (dot, beside) = (at(across), at(across - 20.0));
                assert_eq!(dot == beside, mark == RailMark::Disarmed, "{mark:?}");
                assert!(!seen.contains(&dot), "{mark:?}");
                seen.push(dot);
            }
        }
    }

    #[test]
    fn every_language_fits_in_the_rail_of_a_small_window() {
        let app = TestApp::new("rail-state-languages");
        let opened = Opened::at(&app, Place::Gallery);
        opened.resize(900, 600);
        for (event, ..) in marks() {
            happens(&app, &opened, event);
            opened.assert_every_language_fits(&app);
        }
    }
}

use palaclips_app_core::view::status::state_keys;
use palaclips_engine::events::EngineState;
use slint::Global;

use super::Page;
use crate::ui::{RailMark, RailState, Shell};

impl Page {
    pub(super) fn show_state(&self, state: EngineState) {
        let (word, said) = state_keys(state);
        let mark = match state {
            EngineState::Idle => RailMark::Disarmed,
            EngineState::ReplayArmed => RailMark::Armed,
            EngineState::Recording => RailMark::Recording,
        };
        Shell::get(&self.ui).set_replay(RailState {
            mark,
            word: word.into(),
            said: said.into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::TestApp;
    use palaclips_app_core::view::destination::View;
    use slint::private_unstable_api::re_exports::AccessibleRole;

    use super::super::place_of;
    use super::*;
    use crate::testing::{Opened, label, state_changed};
    use crate::ui::Place;

    const STATES: [(EngineState, RailMark, &str); 3] = [
        (
            EngineState::Recording,
            RailMark::Recording,
            "Enregistrement en cours",
        ),
        (EngineState::ReplayArmed, RailMark::Armed, "Replay armé"),
        (EngineState::Idle, RailMark::Disarmed, "Replay désarmé"),
    ];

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
            for (state, mark, said) in STATES {
                opened.receive(state_changed(state));
                opened.settle();
                assert_eq!(shell.get_replay().mark, mark);
                assert_eq!(says(&opened, said), 1, "{view:?} {state:?}");
            }
        }
    }

    #[test]
    fn a_window_opened_while_the_replay_is_armed_shows_it() {
        let app = TestApp::new("rail-state-opened");
        app.receive(state_changed(EngineState::ReplayArmed));
        let opened = Opened::at(&app, Place::Gallery);
        assert_eq!(says(&opened, "Replay armé"), 1);
    }
}

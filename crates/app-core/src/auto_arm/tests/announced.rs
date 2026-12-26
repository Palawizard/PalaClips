use palaclips_engine::chime::Sound;

use super::*;
use crate::settings::Settings;

// As the engine does it, without the capture a real one starts.
impl Play {
    fn asks_to_arm(&mut self, exe: &str) {
        assert_eq!(self.launch(0, exe), Some(Action::Arm));
        self.ordered(Action::Arm, self.following.played());
    }

    fn ordered(&self, action: Action, game: Option<&str>) {
        let mut passed = self.app.core.passed.lock().expect("passed");
        passed.ordered(action, game.map(str::to_owned));
    }

    fn told(&self) -> (Vec<(String, String)>, Vec<Sound>) {
        (self.app.shell.toasts(), self.app.shell.sounds())
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) {
        self.app.core.update(change).expect("settings");
    }
}

fn armed(game: &str) -> (Vec<(String, String)>, Vec<Sound>) {
    let toast = ("Replay armé".to_owned(), game.to_owned());
    (vec![toast], vec![Sound::ReplayArmed])
}

fn nothing() -> (Vec<(String, String)>, Vec<Sound>) {
    (Vec::new(), Vec::new())
}

#[test]
fn a_replay_armed_for_a_game_is_announced_once_with_its_name() {
    let mut play = Play::new("announced");
    play.change(|settings| {
        let names = &mut settings.engine.storage.game_names;
        names.insert(GAME.to_lowercase(), "Le Jeu".into());
    });
    play.asks_to_arm(GAME);
    assert_eq!(play.told(), nothing(), "not armed yet");
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.told(), armed("Le Jeu"));
    assert_eq!(play.app.shell.notices()[0].opens, Opens::Status);

    play.state(EngineState::Idle);
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.told(), armed("Le Jeu"), "a restart is not an arming");
}

#[test]
fn the_check_that_comes_before_the_replay_is_armed_does_not_forget_the_announcement() {
    let mut play = Play::new("announced-slowly");
    play.asks_to_arm(GAME);
    assert_eq!(play.at(5, None), None);
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.told(), armed("Game"));
}

#[test]
fn a_replay_armed_or_disarmed_by_hand_is_not_announced() {
    let play = Play::new("announced-by-hand");
    play.ordered(Action::Arm, None);
    play.state(EngineState::ReplayArmed);
    play.ordered(Action::EndReplay, None);
    play.state(EngineState::Idle);
    assert_eq!(play.told(), nothing());
}

#[test]
fn an_order_given_by_hand_takes_the_place_of_the_one_of_the_game() {
    for by_hand in [Action::Arm, Action::Disarm] {
        let mut play = Play::new("announced-then-by-hand");
        play.asks_to_arm(GAME);
        play.ordered(by_hand, None);
        play.state(EngineState::ReplayArmed);
        assert_eq!(play.told(), nothing(), "{by_hand:?}");
    }
}

#[test]
fn a_replay_already_armed_is_not_announced() {
    let mut play = Play::new("announced-already");
    play.asks_to_arm(GAME);
    play.app.core.passed.lock().expect("passed").replay_on = true;
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.told(), nothing());
}

#[test]
fn an_arming_that_fails_is_only_told_as_a_failure() {
    let mut play = Play::new("announced-failed");
    play.asks_to_arm(GAME);
    play.app.receive(EngineEvent::Alert {
        severity: Severity::Error,
        text: Localized::new("replay_arm_failed").with("reason", "x"),
        message: String::new(),
    });
    play.state(EngineState::ReplayArmed);
    let (toasts, sounds) = play.told();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].0, "Action impossible");
    assert_eq!(sounds, [Sound::Failed]);
}

#[test]
fn each_confirmation_is_turned_off_on_its_own() {
    for (toast, sound) in [(true, false), (false, true), (false, false)] {
        let mut play = Play::new("announced-quietly");
        play.change(|settings| {
            settings.feedback.toast = toast;
            settings.feedback.sound = sound;
        });
        play.asks_to_arm(GAME);
        play.state(EngineState::ReplayArmed);
        let (toasts, sounds) = play.told();
        assert_eq!((toasts.len(), sounds.len()), (toast.into(), sound.into()));
    }
}

#[test]
fn a_game_launched_again_is_the_one_announced() {
    let mut play = Play::new("announced-again");
    play.launch(0, GAME);
    play.launch(5, NEXT);
    play.close(GAME);
    play.launch(10, GAME);
    assert_eq!(play.following.played(), Some(GAME));
}

#[test]
fn the_order_given_for_a_game_keeps_its_name() {
    let app = TestApp::with_engine("announced-order");
    let mut following = Following::default();
    following.sees(GAME, 1, true);
    let arming_for = || app.core.passed.lock().expect("passed").arming_for.clone();
    app.core.run_for_the_games(Action::EndReplay, &following);
    assert_eq!(arming_for().as_deref(), Some(GAME));
    app.core.run(Action::EndReplay).expect("by hand");
    assert_eq!(arming_for(), None);
}

#[test]
fn the_game_announced_is_the_last_one_still_played() {
    let mut play = Play::new("announced-among-games");
    play.state(EngineState::Recording);
    play.launch(0, GAME);
    play.launch(5, NEXT);
    assert_eq!(play.following.played(), Some(NEXT));
    play.close(NEXT);
    play.at(10, None);
    assert_eq!(play.following.played(), Some(GAME));
}

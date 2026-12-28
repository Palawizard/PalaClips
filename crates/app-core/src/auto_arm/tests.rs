use palaclips_engine::config::CaptureTarget;
use palaclips_engine::events::{EngineEvent, Localized, Severity};

use super::*;
use crate::testing::{TestApp, wait_until};

mod announced;
mod sequences;

const GAME: &str = "Game.exe";
const NEXT: &str = "Next.exe";
const BROWSER: &str = "Browser.exe";

fn full_screen(exe: &str) -> ForegroundWindow {
    ForegroundWindow {
        pid: 1,
        exe_name: exe.into(),
        covers_monitor: true,
        has_caption: false,
        overlay: false,
        steam_game: false,
    }
}

fn windowed(exe: &str) -> ForegroundWindow {
    ForegroundWindow {
        covers_monitor: false,
        has_caption: true,
        ..full_screen(exe)
    }
}

struct Play {
    app: TestApp,
    following: Following,
    start: Instant,
    pid: u32,
}

impl Play {
    fn new(name: &str) -> Self {
        let app = TestApp::new(name);
        app.core
            .update(|settings| settings.auto_arm.enabled = true)
            .expect("settings");
        Self {
            app,
            following: Following::default(),
            start: Instant::now(),
            pid: 1,
        }
    }

    fn state(&self, state: EngineState) {
        self.app.receive(EngineEvent::StateChanged { state });
    }

    fn at(&mut self, secs: u64, window: Option<ForegroundWindow>) -> Option<Action> {
        let now = self.start + Duration::from_secs(secs);
        let core = &self.app.core;
        core.order_for_the_games(&mut self.following, window.as_ref(), now)
    }

    fn launch(&mut self, secs: u64, exe: &str) -> Option<Action> {
        self.app.shell.launch(exe);
        self.pid += 1;
        self.at(secs, Some(self.shown(exe)))
    }

    fn shown(&self, exe: &str) -> ForegroundWindow {
        ForegroundWindow {
            pid: self.pid,
            ..full_screen(exe)
        }
    }

    fn disarm_by_hand(&self) {
        let mut passed = self.app.core.passed.lock().expect("passed");
        passed.ordered(Action::Disarm, None);
        drop(passed);
        self.state(EngineState::Idle);
    }

    fn breaks(&self) {
        self.app.receive(EngineEvent::Alert {
            severity: Severity::Error,
            text: Localized::new("replay_stopped"),
            message: String::new(),
        });
        self.state(EngineState::Idle);
    }

    fn close(&self, exe: &str) {
        self.app.shell.close(exe);
    }

    fn wait_after_a_game(&self, delay_secs: u32) {
        let change = |settings: &mut crate::settings::Settings| {
            settings.auto_arm.delay_secs = delay_secs;
        };
        self.app.core.update(change).expect("settings");
    }
}

#[test]
fn a_game_arms_the_replay_and_its_end_disarms_it_after_the_delay() {
    let mut play = Play::new("auto-arm");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.at(5, None), None);
    play.close(GAME);
    assert_eq!(play.at(10, None), None);
    assert_eq!(play.at(69, None), None);
    assert_eq!(play.at(70, None), Some(Action::EndReplay));
    assert!(!play.following.is_idle(), "the engine has not done it yet");
    play.state(EngineState::Idle);
    assert_eq!(play.at(75, None), None);
    assert!(play.following.is_idle());
    assert_eq!(play.at(200, None), None);
}

#[test]
fn a_steam_game_in_a_window_arms_the_replay() {
    let mut play = Play::new("auto-arm-steam");
    play.app.shell.launch(GAME);
    let steam_game = ForegroundWindow {
        steam_game: true,
        ..windowed(GAME)
    };
    assert_eq!(play.at(0, Some(windowed(BROWSER))), None);
    assert_eq!(play.at(1, Some(steam_game)), Some(Action::Arm));
}

#[test]
fn the_delay_is_the_one_of_the_settings_even_changed_meanwhile() {
    let mut play = Play::new("auto-arm-delay");
    play.wait_after_a_game(0);
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.close(GAME);
    assert_eq!(play.at(5, None), Some(Action::EndReplay));

    play.wait_after_a_game(300);
    play.launch(10, GAME);
    play.close(GAME);
    assert_eq!(play.at(20, None), None);
    assert_eq!(play.at(319, None), None);
    assert_eq!(play.at(320, None), Some(Action::EndReplay));

    play.launch(400, GAME);
    play.close(GAME);
    assert_eq!(play.at(410, None), None);
    play.wait_after_a_game(30);
    assert_eq!(play.at(440, None), Some(Action::EndReplay));
}

#[test]
fn a_game_launched_again_before_the_delay_keeps_the_replay_armed() {
    let mut play = Play::new("auto-arm-again");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.close(GAME);
    play.at(5, None);
    assert_eq!(play.launch(60, GAME), None);
    assert_eq!(play.at(100, None), None);
    play.close(GAME);
    play.at(105, None);
    assert_eq!(play.at(164, None), None);
    assert_eq!(play.at(165, None), Some(Action::EndReplay));
}

#[test]
fn a_replay_disarmed_by_hand_stays_so_until_the_next_game() {
    let mut play = Play::new("auto-arm-by-hand");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.disarm_by_hand();
    assert_eq!(play.at(20, Some(play.shown(GAME))), None);
    assert_eq!(play.launch(30, NEXT), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    play.at(35, None);
    play.disarm_by_hand();
    play.close(NEXT);
    play.at(40, None);
    assert_eq!(play.launch(50, NEXT), None, "still the same game");
}

#[test]
fn the_replay_stays_armed_while_another_game_runs() {
    let mut play = Play::new("auto-arm-two");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.launch(5, NEXT), None);
    play.close(GAME);
    play.at(10, None);
    assert_eq!(play.at(300, None), None);
    play.close(NEXT);
    play.at(310, None);
    assert_eq!(play.at(370, None), Some(Action::EndReplay));
}

#[test]
fn a_game_launched_during_a_recording_arms_the_replay_once_it_is_over() {
    let mut play = Play::new("auto-arm-late");
    play.state(EngineState::Recording);
    assert_eq!(play.launch(0, GAME), None);
    assert_eq!(play.at(5, None), None);
    play.state(EngineState::Idle);
    assert_eq!(play.at(10, None), Some(Action::Arm));
    assert_eq!(play.at(15, None), None);

    play.state(EngineState::Recording);
    play.launch(20, NEXT);
    play.close(GAME);
    play.close(NEXT);
    play.at(25, None);
    play.at(85, None);
    play.state(EngineState::Idle);
    assert_ne!(play.at(90, None), Some(Action::Arm), "the game is over");
}

#[test]
fn a_browser_left_open_after_a_video_does_not_outlive_the_game() {
    for left_before_the_game in [true, false] {
        let mut play = Play::new("auto-arm-browser");
        assert_eq!(play.launch(0, BROWSER), Some(Action::Arm));
        play.state(EngineState::ReplayArmed);
        if left_before_the_game {
            play.at(5, Some(windowed(BROWSER)));
            assert_eq!(play.at(200, None), None, "it may be a game in a window");
        }
        play.launch(210, GAME);
        if !left_before_the_game {
            play.at(220, Some(windowed(BROWSER)));
        }
        play.close(GAME);
        play.at(230, None);
        assert_eq!(play.at(290, None), Some(Action::EndReplay));
    }
}

#[test]
fn a_game_back_in_full_screen_keeps_the_replay_armed_after_the_other_one() {
    let mut play = Play::new("auto-arm-back");
    play.launch(0, GAME);
    let first = play.pid;
    play.state(EngineState::ReplayArmed);
    play.launch(5, NEXT);
    play.at(10, Some(windowed(GAME)));
    let back = ForegroundWindow {
        pid: first,
        ..full_screen(GAME)
    };
    play.at(15, Some(back));
    play.close(NEXT);
    play.at(20, None);
    assert_eq!(play.at(200, None), None);
}

#[test]
fn only_a_steam_game_left_in_a_window_outlives_the_other_game() {
    for (name, steam_game) in [("auto-arm-steam-aside", true), ("auto-arm-aside", false)] {
        let mut play = Play::new(name);
        play.launch(0, GAME);
        let first = play.pid;
        play.state(EngineState::ReplayArmed);
        play.launch(5, NEXT);
        let aside = ForegroundWindow {
            pid: first,
            steam_game,
            ..windowed(GAME)
        };
        play.at(10, Some(aside));
        play.close(NEXT);
        play.at(20, None);
        let ended = play.at(200, None);
        assert_eq!(ended, (!steam_game).then_some(Action::EndReplay));
        if steam_game {
            play.close(GAME);
            assert_eq!(play.at(205, None), None);
            assert_eq!(play.at(265, None), Some(Action::EndReplay));
        }
    }
}

#[test]
fn an_app_ignored_meanwhile_is_no_longer_a_game() {
    let mut play = Play::new("auto-arm-ignored");
    play.launch(0, BROWSER);
    play.state(EngineState::ReplayArmed);
    let ignored = |settings: &mut crate::settings::Settings| {
        settings.engine.games.ignored = vec![BROWSER.into()];
    };
    play.app.core.update(ignored).expect("settings");
    assert_eq!(play.at(5, None), None);
    assert_eq!(play.at(65, None), Some(Action::EndReplay));
}

#[test]
fn a_video_being_written_is_finished_before_the_replay_is_disarmed() {
    let mut play = Play::new("auto-arm-recording");
    play.launch(0, GAME);
    play.state(EngineState::Recording);
    play.close(GAME);
    play.at(5, None);
    assert_eq!(play.at(65, None), None);
    play.state(EngineState::ReplayArmed);
    let post_roll = |ends_in_secs| EngineEvent::PostRoll { ends_in_secs };
    play.app.receive(post_roll(Some(10.0)));
    assert_eq!(play.at(70, None), None);
    play.app.receive(post_roll(None));
    assert_eq!(play.at(75, None), Some(Action::EndReplay));
}

#[test]
fn an_order_left_out_because_a_video_was_starting_is_given_again() {
    let mut play = Play::new("auto-arm-left-out");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    play.state(EngineState::Recording);
    assert_eq!(play.at(5, None), None);
    play.state(EngineState::Idle);
    assert_eq!(play.at(10, None), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    play.close(GAME);
    play.at(15, None);
    assert_eq!(play.at(75, None), Some(Action::EndReplay));
    play.state(EngineState::Recording);
    assert_eq!(play.at(80, None), None);
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.at(85, None), Some(Action::EndReplay));
}

#[test]
fn a_replay_disarmed_by_hand_before_the_next_check_stays_so_after_a_recording() {
    let mut play = Play::new("auto-arm-by-hand-fast");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    play.disarm_by_hand();
    assert_eq!(play.at(5, None), None);
    play.state(EngineState::Recording);
    assert_eq!(play.at(10, None), None);
    play.state(EngineState::Idle);
    assert_eq!(play.at(15, None), None);
    assert_eq!(play.launch(20, NEXT), Some(Action::Arm));
}

#[test]
fn an_arming_left_out_for_a_recording_already_over_at_the_next_check_is_given_again() {
    let mut play = Play::new("auto-arm-short-recording");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    play.state(EngineState::Recording);
    play.state(EngineState::Idle);
    assert_eq!(play.at(5, None), Some(Action::Arm));
}

#[test]
fn a_replay_disarmed_by_hand_right_after_a_recording_stays_so() {
    let mut play = Play::new("auto-arm-by-hand-after-recording");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    play.state(EngineState::Recording);
    assert_eq!(play.at(5, None), None);
    play.state(EngineState::ReplayArmed);
    play.disarm_by_hand();
    assert_eq!(play.at(10, None), None);
    assert_eq!(play.at(15, None), None);
}

#[test]
fn a_replay_disarmed_by_hand_while_it_records_stays_so() {
    let mut play = Play::new("auto-arm-by-hand-while-recording");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    play.state(EngineState::Recording);
    assert_eq!(play.at(5, None), None);
    play.disarm_by_hand();
    assert_eq!(play.at(10, None), None);
    assert_eq!(play.at(15, None), None);
}

#[test]
fn a_replay_disarmed_by_hand_stays_so_when_the_game_came_during_a_recording() {
    let mut play = Play::new("auto-arm-off-after-recording");
    play.state(EngineState::ReplayArmed);
    play.at(0, None);
    play.state(EngineState::Recording);
    assert_eq!(play.launch(5, GAME), None);
    assert_eq!(play.at(1800, None), None);
    play.disarm_by_hand();
    assert_eq!(play.at(1805, None), None);
    assert_eq!(play.launch(1810, NEXT), Some(Action::Arm));
}

#[test]
fn a_replay_disarmed_by_hand_stays_so_when_the_game_came_during_a_clip() {
    let mut play = Play::new("auto-arm-off-after-clip");
    play.state(EngineState::ReplayArmed);
    play.app.receive(EngineEvent::PostRoll {
        ends_in_secs: Some(5.0),
    });
    assert_eq!(play.launch(0, GAME), None);
    play.app
        .receive(EngineEvent::PostRoll { ends_in_secs: None });
    play.disarm_by_hand();
    assert_eq!(play.at(5, None), None);
    assert_eq!(play.launch(10, NEXT), Some(Action::Arm));
}

#[test]
fn a_replay_armed_by_hand_after_the_game_is_not_disarmed_by_an_old_order() {
    let mut play = Play::new("auto-arm-old-order");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.disarm_by_hand();
    play.close(GAME);
    play.at(10, None);
    assert_eq!(play.at(70, None), Some(Action::EndReplay));
    assert!(play.following.is_idle(), "nothing is left to disarm");
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.at(75, None), None);
    play.state(EngineState::Recording);
    assert_eq!(play.at(80, None), None);
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.at(3700, None), None);
}

#[test]
fn a_calibration_during_a_clip_does_not_forget_that_the_game_is_over() {
    let mut play = Play::new("auto-arm-calibration-clip");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.close(GAME);
    play.at(5, None);
    let post_roll = |ends_in_secs| EngineEvent::PostRoll { ends_in_secs };
    play.app.receive(post_roll(Some(10.0)));
    assert_eq!(play.at(65, None), None);
    play.app.receive(post_roll(None));
    play.state(EngineState::Idle);
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.at(70, None), Some(Action::EndReplay));
}

#[test]
fn a_disarming_left_out_for_a_video_already_over_at_the_next_check_is_given_again() {
    let clip = |ends_in_secs| EngineEvent::PostRoll { ends_in_secs };
    let state = |state| EngineEvent::StateChanged { state };
    let recording = [
        state(EngineState::Recording),
        state(EngineState::ReplayArmed),
    ];
    for video in [recording, [clip(Some(3.0)), clip(None)]] {
        let mut play = Play::new("auto-arm-short-video");
        play.launch(0, GAME);
        play.state(EngineState::ReplayArmed);
        play.close(GAME);
        play.at(5, None);
        assert_eq!(play.at(65, None), Some(Action::EndReplay));
        video.into_iter().for_each(|event| play.app.receive(event));
        assert_eq!(play.at(70, None), Some(Action::EndReplay));
        play.state(EngineState::Idle);
        play.state(EngineState::ReplayArmed);
        assert_eq!(play.at(75, None), None, "armed again by hand");
        assert!(play.following.is_idle());
    }
}

#[test]
fn an_arming_that_fails_is_not_tried_again_in_a_loop() {
    let mut play = Play::new("auto-arm-fails");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    for secs in [5, 10, 15] {
        assert_eq!(play.at(secs, None), None);
    }
}

// The measure takes the replay away, then arms it again unless it is told not to.
#[test]
fn a_game_that_ends_during_a_calibration_still_disarms_the_replay() {
    let mut play = Play::new("auto-arm-calibration");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.close(GAME);
    play.at(10, None);
    play.state(EngineState::Idle);
    assert_eq!(play.at(70, None), Some(Action::EndReplay));
    assert_eq!(play.at(75, None), None);
    assert!(play.following.is_idle());
}

#[test]
fn a_game_that_took_the_replay_down_arms_it_again_when_it_comes_back() {
    for seen_closed in [true, false] {
        let mut play = Play::new("auto-arm-crash");
        play.launch(0, GAME);
        play.state(EngineState::ReplayArmed);
        play.at(5, None);
        play.close(GAME);
        play.breaks();
        if seen_closed {
            assert_eq!(play.at(10, None), None);
        }
        assert_eq!(play.launch(12, GAME), Some(Action::Arm), "{seen_closed}");
        assert_eq!(play.at(35, None), None);
    }
}

#[test]
fn a_replay_that_broke_waits_for_the_game_to_be_launched_again() {
    let mut play = Play::new("auto-arm-broke");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.breaks();
    assert_eq!(play.at(10, Some(windowed(GAME))), None);
    assert_eq!(play.at(15, Some(play.shown(GAME))), None);
}

#[test]
fn a_replay_armed_again_by_hand_is_followed_again() {
    let mut play = Play::new("auto-arm-by-hand-again");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.disarm_by_hand();
    play.at(5, None);
    let core = &play.app.core;
    core.passed
        .lock()
        .expect("passed")
        .ordered(Action::Arm, None);
    play.state(EngineState::ReplayArmed);
    play.at(10, None);
    play.breaks();
    assert_eq!(play.launch(15, GAME), Some(Action::Arm));
}

#[test]
fn a_game_launched_again_during_a_recording_arms_the_replay_that_broke_before() {
    let mut play = Play::new("auto-arm-broke-then-records");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.close(GAME);
    play.breaks();
    play.at(10, None);
    play.state(EngineState::Recording);
    assert_eq!(play.launch(20, GAME), None);
    play.state(EngineState::Idle);
    assert_eq!(play.at(25, None), Some(Action::Arm));
}

#[test]
fn a_replay_that_could_not_start_again_is_armed_with_the_next_launch() {
    let mut play = Play::new("auto-arm-not-restarted");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.state(EngineState::Idle);
    play.app.receive(EngineEvent::Alert {
        severity: Severity::Error,
        text: Localized::new("replay_arm_failed"),
        message: String::new(),
    });
    play.close(GAME);
    assert_eq!(play.at(10, None), None);
    assert_eq!(play.launch(20, GAME), Some(Action::Arm));
}

#[test]
fn a_game_back_in_full_screen_beside_another_leaves_a_disarmed_replay_off() {
    let mut play = Play::new("auto-arm-back-in-front");
    play.launch(0, NEXT);
    play.state(EngineState::ReplayArmed);
    play.launch(5, GAME);
    play.disarm_by_hand();
    assert_eq!(play.at(10, Some(windowed(GAME))), None);
    assert_eq!(play.at(15, Some(play.shown(GAME))), None);
    assert_eq!(play.launch(20, "Third.exe"), Some(Action::Arm));
}

#[test]
fn an_order_to_disarm_refused_by_the_engine_does_not_keep_the_replay_off() {
    let mut play = Play::new("auto-arm-disarm-refused");
    play.state(EngineState::Recording);
    assert_eq!(play.launch(0, GAME), None);
    let passed = || play.app.core.passed.lock().expect("passed");
    passed().ordered(Action::Disarm, None);
    play.app.receive(EngineEvent::Alert {
        severity: Severity::Warning,
        text: Localized::new(REPLAY_NOT_DISARMED),
        message: String::new(),
    });
    assert_eq!(play.at(5, None), None);
    play.state(EngineState::Idle);
    assert_eq!(play.at(10, None), Some(Action::Arm));
}

#[test]
fn an_order_given_by_hand_is_noted_with_the_one_that_gave_it() {
    let app = TestApp::with_engine("auto-arm-noted");
    let noted = || {
        let mut passed = app.core.passed.lock().expect("passed");
        passed.read().disarmed_by_hand
    };
    app.core.run(Action::Disarm).expect("disarm");
    assert_eq!(noted(), Some(true));
    app.core.run(Action::EndReplay).expect("end");
    assert_eq!(noted(), None);
}

#[test]
fn a_game_seen_running_again_before_its_window_still_arms_the_replay() {
    let mut play = Play::new("auto-arm-slow-start");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.close(GAME);
    play.breaks();
    play.at(10, None);
    play.app.shell.launch(GAME);
    play.pid += 1;
    assert_eq!(play.at(30, Some(windowed("Launcher.exe"))), None);
    assert_eq!(play.at(35, None), None);
    assert_eq!(play.at(40, Some(play.shown(GAME))), Some(Action::Arm));
}

#[test]
fn the_app_that_was_chosen_is_the_game_even_when_it_is_ignored() {
    let mut play = Play::new("auto-arm-chosen");
    let chosen = |settings: &mut crate::settings::Settings| {
        settings.engine.games.ignored = vec![GAME.into()];
        settings.engine.capture = CaptureTarget::Window {
            exe_name: GAME.into(),
            title_hint: None,
        };
    };
    play.app.core.update(chosen).expect("settings");
    assert_eq!(play.launch(0, GAME), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    for secs in [5, 65, 200] {
        assert_eq!(play.at(secs, None), None);
    }
    play.close(GAME);
    play.at(205, None);
    assert_eq!(play.at(265, None), Some(Action::EndReplay));
}

#[test]
fn a_disarming_that_waits_is_given_up_when_a_game_starts() {
    let mut play = Play::new("auto-arm-given-up");
    play.launch(0, GAME);
    play.state(EngineState::Recording);
    play.close(GAME);
    play.at(5, None);
    play.at(65, None);
    play.launch(70, NEXT);
    play.state(EngineState::ReplayArmed);
    assert_eq!(play.at(75, None), None);
}

#[test]
fn only_what_the_game_track_follows_is_a_game() {
    let mut play = Play::new("auto-arm-lists");
    let listed = |settings: &mut crate::settings::Settings| {
        settings.engine.games.always = vec!["Small.exe".into()];
        settings.engine.games.ignored = vec!["Slides.exe".into()];
    };
    play.app.core.update(listed).expect("settings");
    for exe in ["Small.exe", "Slides.exe", "Notes.exe"] {
        play.app.shell.launch(exe);
    }
    assert_eq!(play.at(0, Some(windowed("Notes.exe"))), None);
    assert_eq!(play.at(1, Some(full_screen("Slides.exe"))), None);
    let small = windowed("Small.exe");
    assert_eq!(play.at(2, Some(small)), Some(Action::Arm));

    let captured = |settings: &mut crate::settings::Settings| {
        settings.engine.capture = CaptureTarget::Window {
            exe_name: "notes.exe".into(),
            title_hint: None,
        };
    };
    play.app.core.update(captured).expect("settings");
    assert_eq!(play.launch(3, "Other.exe"), None);
    let notes = windowed("Notes.exe");
    assert_eq!(play.at(4, Some(notes)), Some(Action::Arm));
}

#[test]
fn games_are_only_followed_once_the_setting_is_on() {
    let app = TestApp::new("auto-arm-setting");
    let set = |on| {
        app.core
            .update(|settings| settings.auto_arm.enabled = on)
            .expect("settings");
    };
    app.core.follow_games();
    assert!(!app.shell.shows(full_screen(GAME)));
    set(true);
    assert!(app.shell.shows(windowed(GAME)));
    set(false);
    assert!(!app.shell.shows(full_screen(GAME)));
    set(true);
    app.core.reset().ok();
    assert!(!app.core.auto_arm().enabled);
    assert!(!app.shell.shows(full_screen(GAME)));
}

#[test]
fn games_are_followed_from_the_start_when_the_setting_is_on() {
    for on in [true, false] {
        let app = TestApp::new("auto-arm-start");
        let set = |settings: &mut crate::settings::Settings| {
            settings.auto_arm.enabled = on;
            settings.engine.replay.arm_on_startup = false;
        };
        app.core.update(set).expect("settings");
        app.core.stop_following_games();
        app.core.begin([]).expect("start");
        assert_eq!(app.shell.shows(windowed(GAME)), on);
        app.core.shutdown();
        assert!(!app.shell.shows(windowed(GAME)));
    }
}

// Without an engine every order fails, and the notification names it.
#[test]
fn a_game_that_closes_is_seen_without_any_window_coming_to_the_front() {
    let app = TestApp::new("auto-arm-thread");
    app.core
        .update(|settings| {
            settings.auto_arm = AutoArm {
                enabled: true,
                delay_secs: 0,
            };
        })
        .expect("settings");
    let ordered = || {
        let toasts = app.shell.toasts().into_iter();
        toasts.map(|(_, body)| body).collect::<Vec<_>>()
    };
    app.shell.launch(GAME);
    assert!(app.shell.shows(full_screen(GAME)));
    wait_until(|| ordered().len() == 1);
    assert!(ordered()[0].contains("Armer"), "{:?}", ordered());
    app.receive(EngineEvent::StateChanged {
        state: EngineState::ReplayArmed,
    });
    app.shell.close(GAME);
    wait_until(|| ordered().len() == 2);
    assert!(ordered()[1].contains("Désarmer"), "{:?}", ordered());
}

#[test]
fn a_watch_that_windows_refuses_is_told_and_tried_again() {
    let app = TestApp::new("auto-arm-refused");
    let set = |on| {
        app.core
            .update(|settings| settings.auto_arm.enabled = on)
            .expect("settings");
    };
    let alerted = || {
        let alerts = app.core.status().expect("status").alerts;
        alerts.iter().any(|alert| alert.text.code == NOT_FOLLOWED)
    };
    app.shell.refuse_to_watch(true);
    set(true);
    assert!(alerted());
    assert_eq!(app.shell.toasts().len(), 1);
    app.shell.refuse_to_watch(false);
    set(false);
    assert!(!alerted());
    set(true);
    assert!(!alerted());
    assert!(app.shell.shows(windowed(GAME)));
}

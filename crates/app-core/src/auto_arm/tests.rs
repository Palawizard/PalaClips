use palaclips_engine::config::CaptureTarget;
use palaclips_engine::events::{EngineEvent, Localized, Severity};
use proptest::prelude::*;

use super::*;
use crate::testing::{TestApp, wait_until};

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
        self.at(secs, Some(full_screen(exe)))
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
    play.state(EngineState::Idle);
    assert_eq!(play.at(20, Some(full_screen(GAME))), None);
    assert_eq!(play.launch(30, NEXT), Some(Action::Arm));
    play.state(EngineState::ReplayArmed);
    play.at(35, None);
    play.state(EngineState::Idle);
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
    play.state(EngineState::Idle);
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
    play.state(EngineState::Idle);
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
    play.state(EngineState::Idle);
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
    play.state(EngineState::Idle);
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
    play.state(EngineState::Idle);
    assert_eq!(play.at(5, None), None);
    assert_eq!(play.launch(10, NEXT), Some(Action::Arm));
}

#[test]
fn a_replay_armed_by_hand_after_the_game_is_not_disarmed_by_an_old_order() {
    let mut play = Play::new("auto-arm-old-order");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.state(EngineState::Idle);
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
    for broke in [true, false] {
        let mut play = Play::new("auto-arm-crash");
        play.launch(0, GAME);
        play.state(EngineState::ReplayArmed);
        play.at(5, None);
        play.close(GAME);
        play.state(EngineState::Idle);
        if broke {
            play.app.receive(EngineEvent::Alert {
                severity: Severity::Error,
                text: Localized::new(REPLAY_STOPPED),
                message: String::new(),
            });
        }
        assert_eq!(play.at(10, None), None);
        assert_eq!(play.launch(30, GAME), broke.then_some(Action::Arm));
        assert_eq!(play.at(35, None), None);
    }
}

#[test]
fn a_game_seen_running_again_before_its_window_still_arms_the_replay() {
    let mut play = Play::new("auto-arm-slow-start");
    play.launch(0, GAME);
    play.state(EngineState::ReplayArmed);
    play.at(5, None);
    play.close(GAME);
    play.state(EngineState::Idle);
    play.app.receive(EngineEvent::Alert {
        severity: Severity::Error,
        text: Localized::new(REPLAY_STOPPED),
        message: String::new(),
    });
    play.at(10, None);
    play.app.shell.launch(GAME);
    assert_eq!(play.at(30, Some(windowed("Launcher.exe"))), None);
    assert_eq!(play.at(35, None), None);
    assert_eq!(play.at(40, Some(full_screen(GAME))), Some(Action::Arm));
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

#[derive(Debug, Clone)]
enum Step {
    Show(usize),
    Close(usize),
    Wait(u64),
    Record(bool),
    Clip(bool),
    RecordJustBeforeTheOrder { over_at_once: bool },
    ByHand { arms: bool },
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        3 => (0..3_usize).prop_map(Step::Show),
        3 => (0..3_usize).prop_map(Step::Close),
        3 => (1..100_u64).prop_map(Step::Wait),
        1 => any::<bool>().prop_map(Step::Record),
        1 => any::<bool>().prop_map(Step::Clip),
        1 => any::<bool>().prop_map(|over_at_once| Step::RecordJustBeforeTheOrder { over_at_once }),
        1 => any::<bool>().prop_map(|arms| Step::ByHand { arms }),
    ];
    prop::collection::vec(step, 1..60)
}

// Like the engine: no order is followed while a video is written, nor said when it changes nothing.
#[derive(Debug, Default)]
struct Simulated {
    armed: bool,
    recording: bool,
    clip: bool,
    records_first: Option<bool>,
    passed: Passed,
}

impl Simulated {
    fn state(&self) -> EngineState {
        match (self.recording, self.armed) {
            (true, _) => EngineState::Recording,
            (false, true) => EngineState::ReplayArmed,
            (false, false) => EngineState::Idle,
        }
    }

    fn tells(&mut self, state: EngineState) {
        self.passed.note(&EngineEvent::StateChanged { state });
    }

    fn record(&mut self, on: bool) {
        if on == self.recording {
            return;
        }
        self.recording = on;
        self.tells(self.state());
    }

    fn follow(&mut self, order: Option<Action>) {
        if order.is_none() {
            return;
        }
        if let Some(over_at_once) = self.records_first.take() {
            self.record(true);
            if over_at_once {
                self.record(false);
            }
        } else {
            self.arm(order == Some(Action::Arm));
        }
    }

    fn arm(&mut self, armed: bool) {
        if self.armed != armed {
            self.armed = armed;
            self.tells(self.state());
        }
    }

    // Someone who disarms the replay also stops what it writes.
    fn arm_by_hand(&mut self, arms: bool) {
        if arms && !self.recording {
            self.arm(true);
        } else if !arms && self.state() != EngineState::Idle {
            (self.armed, self.recording, self.clip) = (false, false, false);
            self.tells(EngineState::Idle);
        }
    }
}

proptest! {
    #[test]
    fn the_replay_follows_the_games_whatever_is_written_meanwhile(steps in steps()) {
        const DELAY: u64 = 60;
        let (start, mut secs) = (Instant::now(), 0);
        let mut following = Following::default();
        let mut engine = Simulated::default();
        let mut open = [false; 3];
        let mut last_open = 0;
        let (mut kept_off, mut kept_on, mut ended) = (false, false, false);
        let pass = |
            following: &mut Following,
            engine: &mut Simulated,
            secs,
            open: [bool; 3],
            shown: Option<usize>,
        | {
            let now = start + Duration::from_secs(secs);
            let named = |exe: &str| exe.parse::<usize>().expect("index");
            following.went_through(engine.passed.read());
            if let Some(game) = shown {
                following.sees(&game.to_string(), true);
            }
            following.check(now, Duration::from_secs(DELAY), |exe| open[named(exe)]);
            let order = following.order(engine.state(), engine.clip, false);
            engine.follow(order);
            order
        };
        for step in steps {
            let mut shown = None;
            match step {
                Step::Show(game) => {
                    open[game] = true;
                    shown = Some(game);
                    ended = false;
                    let exe = game.to_string();
                    if !following.games.iter().any(|known| known.exe == exe) {
                        (kept_off, kept_on) = (false, false);
                    }
                }
                Step::Close(game) => open[game] = false,
                Step::Wait(more) => secs += more,
                Step::Record(on) => engine.record(on),
                Step::Clip(on) => engine.clip = on && engine.armed,
                Step::RecordJustBeforeTheOrder { over_at_once } => {
                    engine.records_first = Some(over_at_once);
                }
                Step::ByHand { arms } => {
                    let was_armed = engine.armed;
                    engine.arm_by_hand(arms);
                    if engine.armed != was_armed {
                        kept_off = !arms;
                        kept_on = arms && following.games.is_empty();
                    }
                }
            }
            if open.contains(&true) {
                last_open = secs;
            }
            let order = pass(&mut following, &mut engine, secs, open, shown);
            prop_assert!(!kept_off || order != Some(Action::Arm), "disarmed by hand");
            if order == Some(Action::EndReplay) {
                prop_assert!(!open.contains(&true));
                prop_assert!(secs - last_open >= DELAY);
                prop_assert!(!ended, "the replay armed since is not the one of a game");
                ended = !engine.armed;
            }
        }
        pass(&mut following, &mut engine, secs, open, None);
        engine.record(false);
        engine = Simulated { armed: engine.armed, passed: engine.passed, ..Simulated::default() };
        let order = pass(&mut following, &mut engine, secs, open, None);
        prop_assert!(!kept_off || order != Some(Action::Arm), "disarmed by hand");
        if open.contains(&true) && !kept_off {
            prop_assert!(engine.armed);
        }
        for wait in [0, DELAY, DELAY] {
            pass(&mut following, &mut engine, secs + wait, [false; 3], None);
        }
        prop_assert!(following.is_idle());
        prop_assert!(!engine.armed || kept_on);
    }
}

use std::sync::Weak;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use palaclips_engine::events::{EngineState, Localized, Severity};
use palaclips_engine::foreground::{CurrentGame, ForegroundWindow};

use crate::AppCore;
use crate::actions::Action;
use crate::settings::AutoArm;
use crate::status::alert;
use crate::tray::TrayAction;

const CHECK: Duration = Duration::from_secs(5);

#[derive(Debug)]
struct Followed {
    exe: String,
    closed: Option<Instant>,
}

// The games seen since the last disarming. One that comes back before the delay was never closed.
#[derive(Debug, Default)]
struct Following {
    games: Vec<Followed>,
    disarms: bool,
}

impl Following {
    fn is_idle(&self) -> bool {
        self.games.is_empty() && !self.disarms
    }

    // True for a game that was not followed yet.
    fn entered(&mut self, exe: &str) -> bool {
        self.disarms = false;
        let known = self.games.iter_mut();
        if let Some(game) = known.into_iter().find(|game| same(&game.exe, exe)) {
            game.closed = None;
            return false;
        }
        self.games.push(Followed {
            exe: exe.to_owned(),
            closed: None,
        });
        true
    }

    fn check(&mut self, now: Instant, delay: Duration, is_running: impl Fn(&str) -> bool) {
        if self.games.is_empty() {
            return;
        }
        self.games.retain_mut(|game| {
            if is_running(&game.exe) {
                game.closed = None;
                return true;
            }
            now.duration_since(*game.closed.get_or_insert(now)) < delay
        });
        self.disarms = self.games.is_empty();
    }
}

fn same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

impl AppCore {
    pub fn auto_arm(&self) -> AutoArm {
        self.read(|settings| settings.auto_arm)
    }

    pub(crate) fn follow_games(&self) {
        let Ok(mut watch) = self.game_watch.lock() else {
            return;
        };
        if !self.auto_arm().enabled {
            *watch = None;
        } else if watch.is_none() {
            let (sender, windows) = channel();
            let started = self.shell.watch_windows(sender).and_then(|started| {
                let core = self.me.clone();
                std::thread::Builder::new()
                    .name("palaclips-auto-arm".into())
                    .spawn(move || follow(&core, &windows))?;
                Ok(started)
            });
            match started {
                Ok(started) => *watch = Some(started),
                Err(error) => {
                    drop(watch);
                    let text = Localized::new("games_not_followed");
                    let text = text.with("reason", error.localized());
                    self.publish(alert(Severity::Warning, text));
                }
            }
        }
    }

    pub(crate) fn stop_following_games(&self) {
        if let Ok(mut watch) = self.game_watch.lock() {
            *watch = None;
        }
    }

    fn game_moved(
        &self,
        following: &mut Following,
        window: Option<&ForegroundWindow>,
        now: Instant,
    ) {
        if let Some(window) = window
            && CurrentGame::of(&self.config()).is_shown_by(window)
            && following.entered(&window.exe_name)
            && self.state() == EngineState::Idle
        {
            tracing::info!(game = window.exe_name, "game launched: the replay is armed");
            self.arm_for_a_game();
        }
        let delay = Duration::from_secs(self.auto_arm().delay_secs.into());
        following.check(now, delay, |exe| self.shell.is_running(exe));
        if following.disarms && !self.is_writing_a_video() {
            following.disarms = false;
            if self.state() == EngineState::ReplayArmed {
                tracing::info!("game closed: the replay is disarmed");
                self.run_for_a_game(Action::Disarm, TrayAction::Disarm);
            }
        }
    }

    fn arm_for_a_game(&self) {
        self.run_for_a_game(Action::Arm, TrayAction::Arm);
    }

    fn run_for_a_game(&self, action: Action, named: TrayAction) {
        self.run_from_outside(action, named.name(self.language(), self.state()));
    }

    fn is_writing_a_video(&self) -> bool {
        let writes = |status: crate::status::AppStatus| {
            status.state == EngineState::Recording || status.clip_ends_at_ms.is_some()
        };
        self.status().is_ok_and(writes)
    }
}

// Asleep until a window comes to the front, unless a game has to be seen closing.
fn follow(core: &Weak<AppCore>, windows: &Receiver<ForegroundWindow>) {
    let mut following = Following::default();
    loop {
        let seen = if following.is_idle() {
            windows.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            windows.recv_timeout(CHECK)
        };
        let window = match seen {
            Ok(window) => Some(window),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let Some(core) = core.upgrade() else { return };
        core.game_moved(&mut following, window.as_ref(), Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::CaptureTarget;
    use palaclips_engine::events::EngineEvent;

    use super::*;
    use crate::testing::{TestApp, wait_until};

    const GAME: &str = "Game.exe";

    fn full_screen(exe: &str) -> ForegroundWindow {
        ForegroundWindow {
            pid: 1,
            exe_name: exe.into(),
            covers_monitor: true,
            has_caption: false,
            overlay: false,
        }
    }

    // The orders reach no engine: each one is told as an action that failed.
    struct Play {
        app: TestApp,
        following: Following,
        start: Instant,
        told: usize,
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
                told: 0,
            }
        }

        fn state(&self, state: EngineState) {
            self.app.receive(EngineEvent::StateChanged { state });
        }

        fn at(&mut self, secs: u64, window: Option<ForegroundWindow>) -> Vec<String> {
            let now = self.start + Duration::from_secs(secs);
            self.app
                .core
                .game_moved(&mut self.following, window.as_ref(), now);
            let toasts = self.app.shell.toasts();
            let new = toasts.iter().skip(self.told);
            let new = new.map(|(_, body)| body.split(" : ").next().unwrap_or(body).to_owned());
            let new = new.collect();
            self.told = toasts.len();
            new
        }

        fn launch(&mut self, secs: u64, exe: &str) -> Vec<String> {
            self.app.shell.launch(exe);
            self.at(secs, Some(full_screen(exe)))
        }
    }

    fn one(orders: &[String], word: &str) {
        assert_eq!(orders.len(), 1, "{orders:?}");
        assert!(orders[0].contains(word), "{orders:?}");
    }

    #[test]
    fn a_game_arms_the_replay_and_its_end_disarms_it_after_the_delay() {
        let mut play = Play::new("auto-arm");
        one(&play.launch(0, GAME), "Armer");
        play.state(EngineState::ReplayArmed);
        assert!(play.at(5, None).is_empty());
        play.app.shell.close(GAME);
        assert!(play.at(10, None).is_empty());
        assert!(play.at(69, None).is_empty());
        one(&play.at(70, None), "Désarmer");
        assert!(play.following.is_idle());
        assert!(play.at(200, None).is_empty());
    }

    #[test]
    fn a_game_launched_again_before_the_delay_keeps_the_replay_armed() {
        let mut play = Play::new("auto-arm-again");
        play.launch(0, GAME);
        play.state(EngineState::ReplayArmed);
        play.app.shell.close(GAME);
        play.at(5, None);
        assert!(play.launch(60, GAME).is_empty());
        assert!(play.at(100, None).is_empty());
        play.app.shell.close(GAME);
        play.at(105, None);
        assert!(play.at(164, None).is_empty());
        one(&play.at(165, None), "Désarmer");
    }

    #[test]
    fn a_replay_disarmed_by_hand_stays_so_until_the_next_game() {
        let mut play = Play::new("auto-arm-by-hand");
        play.launch(0, GAME);
        play.state(EngineState::ReplayArmed);
        play.state(EngineState::Idle);
        assert!(play.launch(20, GAME).is_empty());
        one(&play.launch(30, "Next.exe"), "Armer");
        play.state(EngineState::Idle);
        play.app.shell.close(GAME);
        play.app.shell.close("Next.exe");
        play.at(40, None);
        assert!(play.at(100, None).is_empty(), "nothing left to disarm");
    }

    #[test]
    fn the_replay_stays_armed_while_another_game_runs() {
        let mut play = Play::new("auto-arm-two");
        play.launch(0, GAME);
        play.state(EngineState::ReplayArmed);
        assert!(play.launch(5, "Next.exe").is_empty());
        play.app.shell.close(GAME);
        play.at(10, None);
        assert!(play.at(300, None).is_empty());
        play.app.shell.close("Next.exe");
        play.at(310, None);
        one(&play.at(370, None), "Désarmer");
    }

    #[test]
    fn a_video_being_written_is_finished_before_the_replay_is_disarmed() {
        let mut play = Play::new("auto-arm-recording");
        play.launch(0, GAME);
        play.state(EngineState::Recording);
        play.app.shell.close(GAME);
        play.at(5, None);
        assert!(play.at(65, None).is_empty());
        play.state(EngineState::ReplayArmed);
        let post_roll = |ends_in_secs| EngineEvent::PostRoll { ends_in_secs };
        play.app.receive(post_roll(Some(10.0)));
        play.told = play.app.shell.toasts().len();
        assert!(play.at(70, None).is_empty());
        play.app.receive(post_roll(None));
        one(&play.at(75, None), "Désarmer");
    }

    #[test]
    fn a_disarming_that_waits_is_given_up_when_a_game_starts() {
        let mut play = Play::new("auto-arm-given-up");
        play.launch(0, GAME);
        play.state(EngineState::Recording);
        play.app.shell.close(GAME);
        play.at(5, None);
        play.at(65, None);
        play.launch(70, "Next.exe");
        play.state(EngineState::ReplayArmed);
        assert!(play.at(75, None).is_empty());
    }

    #[test]
    fn only_what_the_game_track_follows_is_a_game() {
        let mut play = Play::new("auto-arm-lists");
        let windowed = |exe: &str| ForegroundWindow {
            covers_monitor: false,
            has_caption: true,
            ..full_screen(exe)
        };
        play.app
            .core
            .update(|settings| {
                settings.engine.games.always = vec!["Small.exe".into()];
                settings.engine.games.ignored = vec!["Slides.exe".into()];
            })
            .expect("settings");
        for exe in ["Small.exe", "Slides.exe", "Notes.exe"] {
            play.app.shell.launch(exe);
        }
        assert!(play.at(0, Some(windowed("Notes.exe"))).is_empty());
        assert!(play.at(1, Some(full_screen("Slides.exe"))).is_empty());
        one(&play.at(2, Some(windowed("Small.exe"))), "Armer");

        play.app
            .core
            .update(|settings| {
                settings.engine.capture = CaptureTarget::Window {
                    exe_name: "notes.exe".into(),
                    title_hint: None,
                };
            })
            .expect("settings");
        assert!(play.launch(3, "Other.exe").is_empty());
        one(&play.at(4, Some(windowed("Notes.exe"))), "Armer");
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
        app.shell.launch(GAME);
        assert!(app.shell.shows(full_screen(GAME)));
        wait_until(|| app.shell.toasts().len() == 1);
        set(false);
        assert!(!app.shell.shows(full_screen("Next.exe")));
        set(true);
        app.core.reset().ok();
        assert!(!app.core.auto_arm().enabled);
        assert!(!app.shell.shows(full_screen("Next.exe")));
    }
}

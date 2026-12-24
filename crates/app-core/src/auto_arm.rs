use std::sync::Weak;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use palaclips_engine::events::{EngineEvent, EngineState, Localized};
use palaclips_engine::foreground::{CurrentGame, ForegroundWindow};

use crate::AppCore;
use crate::actions::Action;
use crate::settings::AutoArm;
use crate::status::{ActiveAlert, REPLAY_STOPPED};
use crate::tray::TrayAction;

#[cfg(not(test))]
const CHECK: Duration = Duration::from_secs(5);
#[cfg(test)]
const CHECK: Duration = Duration::from_millis(10);
const NOT_FOLLOWED: &str = "games_not_followed";

#[derive(Debug)]
struct Followed {
    exe: String,
    closed: Option<Instant>,
    was_closed: bool,
    looks_like_a_game: bool,
}

// What the engine went through between two checks: a state may come and go without being seen.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Passed {
    armed: bool,
    idle: bool,
    video: bool,
    // Kept from one check to the next: a recording does not say what goes on under it.
    replay_on: bool,
}

impl Passed {
    fn read(&mut self) -> Self {
        let next = Self {
            replay_on: self.replay_on,
            ..Self::default()
        };
        std::mem::replace(self, next)
    }

    pub(crate) fn note(&mut self, event: &EngineEvent) {
        match event {
            EngineEvent::StateChanged { state } => match state {
                EngineState::ReplayArmed => (self.armed, self.replay_on) = (true, true),
                EngineState::Idle => (self.idle, self.replay_on) = (true, false),
                EngineState::Recording => self.video = true,
            },
            EngineEvent::PostRoll { .. } => self.video = true,
            _ => {}
        }
    }
}

// The engine leaves out an order that comes while a video starts: it stays asked until its effect is seen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Due {
    #[default]
    No,
    Wanted,
    Asked,
}

impl Due {
    fn ask(&mut self) -> bool {
        let wanted = *self == Self::Wanted;
        if wanted {
            *self = Self::Asked;
        }
        wanted
    }

    fn ask_again(&mut self) {
        if *self == Self::Asked {
            *self = Self::Wanted;
        }
    }

    fn settle(&mut self, done: bool, left_out: bool) {
        if done {
            *self = Self::No;
        } else if left_out {
            self.ask_again();
        }
    }
}

// The games seen since the last disarming. One that comes back before the delay was never closed.
#[derive(Debug, Default)]
struct Following {
    games: Vec<Followed>,
    arms: Due,
    disarms: Due,
    came_back: bool,
    replay_on: bool,
}

impl Following {
    fn is_idle(&self) -> bool {
        self.games.is_empty() && self.disarms == Due::No
    }

    fn went_through(&mut self, passed: Passed) {
        self.replay_on = passed.replay_on;
        self.arms.settle(passed.armed, passed.video);
        // A calibration looks idle too, then arms the replay again.
        let disarmed = passed.idle && self.disarms == Due::Asked;
        self.disarms.settle(disarmed, passed.video);
    }

    fn sees(&mut self, exe: &str, is_a_game: bool) {
        let place = self.games.iter().position(|game| same(&game.exe, exe));
        match place {
            Some(place) => {
                let game = &mut self.games[place];
                game.looks_like_a_game = is_a_game;
                if is_a_game {
                    game.closed = None;
                    self.came_back |= std::mem::take(&mut game.was_closed);
                }
            }
            None if is_a_game => {
                self.disarms = Due::No;
                self.arms = Due::Wanted;
                self.games.push(Followed {
                    exe: exe.to_owned(),
                    closed: None,
                    was_closed: false,
                    looks_like_a_game: true,
                });
            }
            None => {}
        }
        // A browser left open after a video in full screen must not outlive the real game.
        if self.games.iter().any(|game| game.looks_like_a_game) {
            self.games.retain(|game| game.looks_like_a_game);
        }
    }

    fn check(&mut self, now: Instant, delay: Duration, is_open: impl Fn(&str) -> bool) {
        if self.games.is_empty() {
            return;
        }
        self.games.retain_mut(|game| {
            if is_open(&game.exe) {
                game.closed = None;
                return true;
            }
            game.was_closed = true;
            now.duration_since(*game.closed.get_or_insert(now)) < delay
        });
        if self.games.is_empty() {
            self.arms = Due::No;
            self.disarms = Due::Wanted;
            self.came_back = false;
        }
    }

    // `lost` tells a replay that broke, often with its game, from one that someone disarmed.
    fn order(&mut self, state: EngineState, clip_in_progress: bool, lost: bool) -> Option<Action> {
        if self.replay_on {
            self.arms = Due::No;
        }
        if state == EngineState::Recording || clip_in_progress {
            self.arms.ask_again();
            self.disarms.ask_again();
            return None;
        }
        if state == EngineState::ReplayArmed {
            self.arms = Due::No;
            self.came_back = false;
            return self.disarms.ask().then_some(Action::EndReplay);
        }
        if std::mem::take(&mut self.came_back) && lost {
            self.arms = Due::Wanted;
        }
        if self.arms.ask() {
            return Some(Action::Arm);
        }
        // Said once: only a calibration, which looks idle, would arm the replay again.
        let disarms = std::mem::take(&mut self.disarms);
        (disarms == Due::Wanted).then_some(Action::EndReplay)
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
        self.clear_alert(NOT_FOLLOWED);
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
                    tracing::warn!(%error, "windows coming to the front are not followed");
                    self.tell_without_a_window(&[], &Localized::new(NOT_FOLLOWED));
                }
            }
        }
    }

    pub(crate) fn stop_following_games(&self) {
        if let Ok(mut watch) = self.game_watch.lock() {
            *watch = None;
        }
    }

    fn order_for_the_games(
        &self,
        following: &mut Following,
        window: Option<&ForegroundWindow>,
        now: Instant,
    ) -> Option<Action> {
        let passed = self.passed.lock().map(|mut passed| passed.read());
        following.went_through(passed.unwrap_or_default());
        let game = CurrentGame::of(&self.config());
        if let Some(window) = window {
            following.sees(&window.exe_name, game.is_shown_by(window));
        }
        let delay = Duration::from_secs(self.auto_arm().delay_secs.into());
        following.check(now, delay, |exe| {
            game.may_be(exe) && self.shell.is_running(exe)
        });
        let status = self.status().ok()?;
        let lost = |alert: &ActiveAlert| alert.text.code == REPLAY_STOPPED;
        following.order(
            status.state,
            status.clip_ends_at_ms.is_some(),
            status.alerts.iter().any(lost),
        )
    }

    fn run_for_the_games(&self, order: Action) {
        tracing::info!(?order, "a game started or ended");
        let named = if order == Action::Arm {
            TrayAction::Arm
        } else {
            TrayAction::Disarm
        };
        self.run_from_outside(order, named.name(self.language(), self.state()));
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
        let order = core.order_for_the_games(&mut following, window.as_ref(), Instant::now());
        if let Some(order) = order {
            core.run_for_the_games(order);
        }
    }
}

#[cfg(test)]
mod tests;

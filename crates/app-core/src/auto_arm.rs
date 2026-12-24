use std::sync::Weak;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use palaclips_engine::events::{EngineState, Localized};
use palaclips_engine::foreground::{CurrentGame, ForegroundWindow};

use crate::AppCore;
use crate::actions::Action;
use crate::settings::AutoArm;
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
    looks_like_a_game: bool,
}

// The games seen since the last disarming. One that comes back before the delay was never closed.
#[derive(Debug, Default)]
struct Following {
    games: Vec<Followed>,
    arms: bool,
    disarms: bool,
}

impl Following {
    fn is_idle(&self) -> bool {
        self.games.is_empty() && !self.disarms
    }

    fn sees(&mut self, exe: &str, is_a_game: bool) {
        let place = self.games.iter().position(|game| same(&game.exe, exe));
        match place {
            Some(place) => {
                let game = &mut self.games[place];
                game.looks_like_a_game = is_a_game;
                if is_a_game {
                    game.closed = None;
                }
            }
            None if is_a_game => {
                self.disarms = false;
                self.arms = true;
                self.games.push(Followed {
                    exe: exe.to_owned(),
                    closed: None,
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
            now.duration_since(*game.closed.get_or_insert(now)) < delay
        });
        if self.games.is_empty() {
            self.arms = false;
            self.disarms = true;
        }
    }

    // What waits for the end of a video being written stays due.
    fn order(&mut self, state: EngineState, clip_in_progress: bool) -> Option<Action> {
        if state == EngineState::Recording || clip_in_progress {
            return None;
        }
        let (arms, disarms) = (
            std::mem::take(&mut self.arms),
            std::mem::take(&mut self.disarms),
        );
        match state {
            EngineState::Idle if arms => Some(Action::Arm),
            EngineState::ReplayArmed if disarms => Some(Action::EndReplay),
            _ => None,
        }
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
                    let text = Localized::new(NOT_FOLLOWED).with("reason", error.localized());
                    self.tell_without_a_window(&[], &text);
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
        let config = self.config();
        if let Some(window) = window {
            let is_a_game = CurrentGame::of(&config).is_shown_by(window);
            following.sees(&window.exe_name, is_a_game);
        }
        let delay = Duration::from_secs(self.auto_arm().delay_secs.into());
        following.check(now, delay, |exe| {
            !config.games.is_ignored(exe) && self.shell.is_running(exe)
        });
        let status = self.status().ok()?;
        following.order(status.state, status.clip_ends_at_ms.is_some())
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

use std::sync::Weak;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use palaclips_engine::chime::Sound;
use palaclips_engine::events::{EngineEvent, EngineState, Localized};
use palaclips_engine::foreground::{CurrentGame, ForegroundWindow};

use crate::AppCore;
use crate::actions::Action;
use crate::notice::Opens;
use crate::settings::AutoArm;
use crate::status::{REPLAY_ARM_FAILED, REPLAY_NOT_DISARMED};
use crate::tray::TrayAction;
use crate::view::games::app_name;

#[cfg(not(test))]
const CHECK: Duration = Duration::from_secs(5);
#[cfg(test)]
const CHECK: Duration = Duration::from_millis(10);
const NOT_FOLLOWED: &str = "games_not_followed";

#[derive(Debug)]
struct Followed {
    exe: String,
    pid: u32,
    closed: Option<Instant>,
    looks_like_a_game: bool,
    // Known, but no longer enough to keep the replay armed.
    aside: bool,
}

// What the engine went through between two checks: a state may come and go without being seen.
#[derive(Debug, Default)]
pub(crate) struct Passed {
    armed: bool,
    idle: bool,
    video: bool,
    // Kept from one check to the next: a recording does not say what goes on under it.
    replay_on: bool,
    disarmed_by_hand: Option<bool>,
    // The game the replay is being armed for, until it is armed or cannot be.
    arming_for: Option<String>,
}

impl Passed {
    pub(crate) fn ordered(&mut self, action: Action, game: Option<String>) {
        if matches!(action, Action::Arm | Action::Disarm | Action::EndReplay) {
            self.arming_for = game;
        }
        match action {
            Action::Arm => self.disarmed_by_hand = Some(false),
            Action::Disarm => self.disarmed_by_hand = Some(true),
            _ => {}
        }
    }

    fn read(&mut self) -> Self {
        let next = Self {
            replay_on: self.replay_on,
            arming_for: self.arming_for.take(),
            ..Self::default()
        };
        std::mem::replace(self, next)
    }

    // Gives the game the replay has just been armed for.
    pub(crate) fn note(&mut self, event: &EngineEvent) -> Option<String> {
        match event {
            EngineEvent::StateChanged { state } => match state {
                EngineState::ReplayArmed => {
                    let was_on = std::mem::replace(&mut self.replay_on, true);
                    self.armed = true;
                    return self.arming_for.take().filter(|_| !was_on);
                }
                EngineState::Idle => (self.idle, self.replay_on) = (true, false),
                EngineState::Recording => self.video = true,
            },
            EngineEvent::PostRoll { .. } => self.video = true,
            EngineEvent::Alert { text, .. } if text.code == REPLAY_ARM_FAILED => {
                self.arming_for = None;
            }
            EngineEvent::Alert { text, .. } if text.code == REPLAY_NOT_DISARMED => {
                self.disarmed_by_hand = None;
            }
            _ => {}
        }
        None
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

// The games seen since the last disarming. One that comes back before the delay keeps it from happening.
#[derive(Debug, Default)]
struct Following {
    games: Vec<Followed>,
    arms: Due,
    disarms: Due,
    replay_on: bool,
    kept_off: bool,
}

impl Following {
    fn is_idle(&self) -> bool {
        self.games.is_empty() && self.disarms == Due::No
    }

    fn played(&self) -> Option<&str> {
        let open = |game: &&Followed| game.looks_like_a_game && game.closed.is_none();
        let played = self.games.iter().rev().find(open);
        played.or(self.games.last()).map(|game| game.exe.as_str())
    }

    fn went_through(&mut self, passed: Passed) {
        self.replay_on = passed.replay_on;
        self.kept_off = passed.disarmed_by_hand.unwrap_or(self.kept_off);
        self.arms
            .settle(passed.armed || self.kept_off, passed.video);
        // A calibration looks idle too, then arms the replay again.
        let disarmed = passed.idle && self.disarms == Due::Asked;
        self.disarms.settle(disarmed, passed.video);
    }

    fn sees(&mut self, exe: &str, pid: u32, is_a_game: bool) {
        let known = self.games.iter().position(|game| same(&game.exe, exe));
        // The last one launched comes last.
        if let Some(place) = known.filter(|place| self.games[*place].pid != pid) {
            self.games[place..].rotate_left(1);
        }
        let known = self.games.iter_mut().find(|game| same(&game.exe, exe));
        match known {
            Some(game) if is_a_game => {
                // Launched again: a replay that broke starts again, one disarmed by hand stays off.
                if std::mem::replace(&mut game.pid, pid) != pid && !self.kept_off {
                    self.arms = Due::Wanted;
                }
                game.closed = None;
                game.aside = false;
                game.looks_like_a_game = true;
            }
            Some(game) => game.looks_like_a_game = false,
            None if is_a_game => {
                self.disarms = Due::No;
                self.arms = Due::Wanted;
                self.kept_off = false;
                self.games.push(Followed {
                    exe: exe.to_owned(),
                    pid,
                    closed: None,
                    looks_like_a_game: true,
                    aside: false,
                });
            }
            None => {}
        }
        // A browser left open after a video in full screen must not outlive the real game.
        if self.games.iter().any(|game| game.looks_like_a_game) {
            for game in &mut self.games {
                game.aside |= !game.looks_like_a_game;
            }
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
        if self.games.iter().all(|game| game.aside) {
            self.games.clear();
            self.arms = Due::No;
            self.disarms = Due::Wanted;
        }
    }

    fn order(&mut self, state: EngineState, clip_in_progress: bool) -> Option<Action> {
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
            return self.disarms.ask().then_some(Action::EndReplay);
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
            following.sees(&window.exe_name, window.pid, game.is_shown_by(window));
        }
        let delay = Duration::from_secs(self.auto_arm().delay_secs.into());
        following.check(now, delay, |exe| {
            game.may_be(exe) && self.shell.is_running(exe)
        });
        let status = self.status().ok()?;
        following.order(status.state, status.has_a_clip_running())
    }

    fn run_for_the_games(&self, order: Action, following: &Following) {
        tracing::info!(?order, "a game started or ended");
        let named = if order == Action::Arm {
            TrayAction::Arm
        } else {
            TrayAction::Disarm
        };
        let done = self.run_for(order, following.played().map(str::to_owned));
        self.answer_outside(done, named.name(self.language(), self.state()));
    }

    // The failure of an arming has its own notification, and a disarming has none.
    pub(crate) fn say_armed(&self, game: &str) {
        self.chime(Sound::ReplayArmed);
        let name = app_name(&self.config().storage.game_names, game).to_owned();
        self.confirm("toast.replayArmed", name, Opens::Status, Vec::new());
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
            core.run_for_the_games(order, &following);
        }
    }
}

#[cfg(test)]
mod tests;

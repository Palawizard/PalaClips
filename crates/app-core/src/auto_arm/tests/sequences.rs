use proptest::prelude::*;

use super::super::*;

#[derive(Debug, Clone)]
enum Step {
    Show(usize),
    Window(usize),
    Relaunch(usize),
    Close(usize),
    Break,
    Wait(u64),
    Record(bool),
    Clip(bool),
    RecordJustBeforeTheOrder { over_at_once: bool },
    ByHand { arms: bool },
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        3 => (0..3_usize).prop_map(Step::Show),
        1 => (0..3_usize).prop_map(Step::Window),
        1 => (0..3_usize).prop_map(Step::Relaunch),
        3 => (0..3_usize).prop_map(Step::Close),
        1 => Just(Step::Break),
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
    armed_for: Vec<String>,
    announced: Vec<String>,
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
        let game = self.passed.note(&EngineEvent::StateChanged { state });
        self.announced.extend(game);
    }

    fn record(&mut self, on: bool) {
        if on == self.recording {
            return;
        }
        self.recording = on;
        self.tells(self.state());
    }

    fn follow(&mut self, order: Option<Action>, game: Option<&str>) {
        let Some(order) = order else {
            return;
        };
        self.passed.ordered(order, game.map(str::to_owned));
        if let Some(over_at_once) = self.records_first.take() {
            self.record(true);
            if over_at_once {
                self.record(false);
            }
        } else {
            let arms = order == Action::Arm;
            if arms && !self.armed {
                self.armed_for.extend(game.map(str::to_owned));
            }
            self.arm(arms);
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
            self.passed.ordered(Action::Arm, None);
            self.arm(true);
        } else if !arms && self.state() != EngineState::Idle {
            self.passed.ordered(Action::Disarm, None);
            self.breaks();
        }
    }

    fn breaks(&mut self) {
        if self.state() != EngineState::Idle {
            (self.armed, self.recording, self.clip) = (false, false, false);
            self.tells(EngineState::Idle);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Off {
    ByHand,
    Broken,
}

// What the requirement says of the replay, whatever the way the games are followed.
#[derive(Debug, Default)]
struct Expected {
    open: [bool; 3],
    known: [bool; 3],
    full_screen: [bool; 3],
    closed_at: [u64; 3],
    pids: [u32; 3],
    off: Option<Off>,
    armed_alone: bool,
    ended: bool,
}

impl Expected {
    fn shows(&mut self, game: usize) {
        let launched = !std::mem::replace(&mut self.open[game], true);
        self.pids[game] += u32::from(launched);
        self.full_screen[game] = true;
        self.ended = false;
        if !std::mem::replace(&mut self.known[game], true) {
            (self.off, self.armed_alone) = (None, false);
        } else if launched && self.off == Some(Off::Broken) {
            self.off = None;
        }
    }

    fn forgets(&mut self, secs: u64, all_over: bool) {
        for game in 0..3 {
            let long_closed = secs - self.closed_at[game] >= Session::DELAY;
            self.known[game] &= !all_over && (self.open[game] || !long_closed);
        }
    }

    fn follows_the_hand(&mut self, engine: &mut Simulated, arms: bool, without_game: bool) {
        let before = engine.state();
        engine.arm_by_hand(arms);
        if engine.state() != before {
            self.off = (!arms).then_some(Off::ByHand);
            self.armed_alone = arms && without_game;
        }
    }
}

struct Session {
    start: Instant,
    secs: u64,
    following: Following,
    engine: Simulated,
}

impl Session {
    const DELAY: u64 = 60;

    fn pass(&mut self, open: [bool; 3], window: Option<(usize, u32, bool)>) -> Passes {
        let now = self.start + Duration::from_secs(self.secs);
        let place = |exe: &str| exe.parse::<usize>().expect("index");
        self.following.went_through(self.engine.passed.read());
        if let Some((game, pid, is_a_game)) = window {
            self.following.sees(&game.to_string(), pid, is_a_game);
        }
        let games = self.following.games.iter().filter(|game| !game.aside);
        let followed = games.map(|game| place(&game.exe)).collect();
        let delay = Duration::from_secs(Self::DELAY);
        self.following.check(now, delay, |exe| open[place(exe)]);
        let order = self.following.order(self.engine.state(), self.engine.clip);
        self.engine.follow(order, self.following.played());
        Passes { order, followed }
    }
}

#[derive(Debug)]
struct Passes {
    order: Option<Action>,
    followed: Vec<usize>,
}

impl Passes {
    fn holds(&self, expected: &Expected, secs: u64) -> Result<(), TestCaseError> {
        prop_assert!(expected.off.is_none() || self.order != Some(Action::Arm));
        let played = |game: usize| expected.open[game] && expected.full_screen[game];
        prop_assert!(!(0..3).any(played) || self.order != Some(Action::EndReplay));
        for game in &self.followed {
            let long_closed = secs - expected.closed_at[*game] >= Session::DELAY;
            let over = !expected.open[*game] && long_closed;
            prop_assert!(over || self.order != Some(Action::EndReplay));
        }
        Ok(())
    }
}

proptest! {
    #[test]
    fn the_replay_follows_the_games_whatever_is_written_meanwhile(steps in steps()) {
        let mut session = Session {
            start: Instant::now(),
            secs: 0,
            following: Following::default(),
            engine: Simulated::default(),
        };
        let mut expected = Expected::default();
        for step in steps {
            let mut window = None;
            match step {
                Step::Show(game) => {
                    expected.shows(game);
                    window = Some((game, expected.pids[game], true));
                }
                Step::Window(game) if expected.open[game] => {
                    expected.full_screen[game] = false;
                    window = Some((game, expected.pids[game], false));
                }
                Step::Window(_) => {}
                Step::Relaunch(game) => {
                    expected.open[game] = false;
                    expected.shows(game);
                    window = Some((game, expected.pids[game], true));
                }
                Step::Close(game) => {
                    if std::mem::take(&mut expected.open[game]) {
                        expected.closed_at[game] = session.secs;
                    }
                }
                Step::Break => {
                    if session.engine.armed {
                        expected.off.get_or_insert(Off::Broken);
                        expected.armed_alone = false;
                    }
                    session.engine.breaks();
                }
                Step::Wait(more) => session.secs += more,
                Step::Record(on) => session.engine.record(on),
                Step::Clip(on) => session.engine.clip = on && session.engine.armed,
                Step::RecordJustBeforeTheOrder { over_at_once } => {
                    session.engine.records_first = Some(over_at_once);
                }
                Step::ByHand { arms } => {
                    let without_game = session.following.games.is_empty();
                    expected.follows_the_hand(&mut session.engine, arms, without_game);
                }
            }
            let passes = session.pass(expected.open, window);
            passes.holds(&expected, session.secs)?;
            expected.forgets(session.secs, session.following.games.is_empty());
            if passes.order == Some(Action::EndReplay) {
                prop_assert!(!expected.ended, "the replay armed since is not the one of a game");
                expected.ended = !session.engine.armed;
            }
        }
        session.pass(expected.open, None).holds(&expected, session.secs)?;
        session.engine.record(false);
        (session.engine.clip, session.engine.records_first) = (false, None);
        let passes = session.pass(expected.open, None);
        passes.holds(&expected, session.secs)?;
        if passes.followed.iter().any(|game| expected.open[*game]) {
            prop_assert_eq!(session.engine.armed, expected.off.is_none());
        }
        for wait in [0, Session::DELAY, Session::DELAY] {
            session.secs += wait;
            session.pass([false; 3], None);
        }
        prop_assert_eq!(&session.engine.announced, &session.engine.armed_for);
        prop_assert!(session.following.is_idle());
        prop_assert!(!session.engine.armed || expected.armed_alone);
    }
}

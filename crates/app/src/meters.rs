use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use palaclips_app_core::AppCore;
use palaclips_app_core::view::format::decibel_label;
use palaclips_app_core::view::levels::{Meters, SpokenPace};
use palaclips_engine::events::{EngineEvent, EngineState};
use slint::{ComponentHandle, Global, SharedString, Timer, TimerMode};

use crate::rows::Rows;
use crate::ui::{Level, Levels, MainWindow, Motion};
use crate::wiring::with;

const FRAME: Duration = Duration::from_millis(33);

struct State {
    meters: Meters,
    spoken: SpokenPace,
    shown: bool,
    in_background: bool,
}

// One set for the whole window: the status page and the audio page show the same tracks.
pub struct LevelMeters {
    ui: MainWindow,
    core: Arc<AppCore>,
    state: RefCell<State>,
    timer: Timer,
    levels: Rows<Level>,
    peaks: Rows<SharedString>,
    spoken_peaks: Rows<SharedString>,
}

impl LevelMeters {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>) -> Rc<Self> {
        let meters = Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            state: RefCell::new(State {
                meters: Meters::default(),
                spoken: SpokenPace::default(),
                shown: true,
                in_background: false,
            }),
            timer: Timer::default(),
            levels: Rows::default(),
            peaks: Rows::default(),
            spoken_peaks: Rows::default(),
        };
        let shown = Levels::get(ui);
        shown.set_meters(meters.levels.model());
        shown.set_peaks(meters.peaks.model());
        shown.set_spoken_peaks(meters.spoken_peaks.model());
        Rc::new(meters)
    }

    pub fn receive(self: &Rc<Self>, event: &EngineEvent) {
        match event {
            EngineEvent::AudioLevels { levels } => {
                let mut state = self.state.borrow_mut();
                state.meters.push(levels, Instant::now());
            }
            EngineEvent::CaptureStarted { .. }
            | EngineEvent::StateChanged {
                state: EngineState::Idle,
            } => self.state.borrow_mut().meters.clear(),
            _ => return,
        }
        self.follow();
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.timer.running()
    }

    pub fn resize(&self, tracks: usize) {
        self.state.borrow_mut().meters.resize(tracks);
        self.draw();
    }

    pub fn show(self: &Rc<Self>, shown: bool) {
        self.state.borrow_mut().shown = shown;
        if shown {
            self.follow();
        } else {
            self.state.borrow_mut().meters.resize(0);
        }
    }

    pub fn set_focused(self: &Rc<Self>, focused: bool) {
        self.state.borrow_mut().in_background = !focused;
        if focused {
            self.follow();
        }
    }

    // Without the focus, the meters only move with each level received.
    fn follow(self: &Rc<Self>) {
        let state = self.state.borrow();
        let (shown, in_background) = (state.shown, state.in_background);
        drop(state);
        if !shown {
            return;
        }
        if in_background {
            self.step();
        } else if !self.timer.running() {
            let meters = Rc::downgrade(self);
            self.timer.start(TimerMode::Repeated, FRAME, move || {
                with(&meters, |meters| meters.step());
            });
        }
    }

    fn step(&self) {
        let mut state = self.state.borrow_mut();
        let animated = Motion::get(&self.ui).get_allowed() && !state.in_background;
        let moving = state.meters.draw(Instant::now(), animated) && state.shown;
        if !moving {
            state.spoken.hurry();
        }
        if !moving || state.in_background {
            self.timer.stop();
        }
        drop(state);
        self.draw();
    }

    fn draw(&self) {
        let language = self.core.language();
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let meters = state.meters.all();
        let levels = meters.iter().map(|meter| Level {
            fill: meter.fill() as f32,
            hold: meter.hold() as f32,
        });
        self.levels.replace(levels.collect());
        let peaks: Vec<SharedString> = meters
            .iter()
            .map(|meter| decibel_label(language, meter.shown_db()).into())
            .collect();
        if self.spoken_peaks.len() != peaks.len() {
            state.spoken.hurry();
        }
        if state.spoken.due(Instant::now()) {
            self.spoken_peaks.replace(peaks.clone());
        }
        self.peaks.replace(peaks);
    }
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::testing::{TestApp, capture_started};
    use slint::Model;

    use super::*;
    use crate::testing::{Screen, draw_without_a_screen};

    fn meters(app: &TestApp) -> (Rc<LevelMeters>, Screen) {
        let screen = draw_without_a_screen();
        let ui = MainWindow::new().expect("window");
        let meters = LevelMeters::new(&ui, &app.core);
        meters.resize(2);
        (meters, screen)
    }

    fn first(meters: &LevelMeters) -> Level {
        let shown = Levels::get(&meters.ui).get_meters();
        shown.row_data(0).expect("meter")
    }

    fn levels(level: f32) -> EngineEvent {
        EngineEvent::AudioLevels {
            levels: vec![level, level],
        }
    }

    const STOPPED: EngineEvent = EngineEvent::StateChanged {
        state: EngineState::Idle,
    };

    #[test]
    fn the_meters_only_run_at_full_speed_with_the_focus() {
        let app = TestApp::new("meters-focus");
        let (meters, _screen) = meters(&app);
        meters.set_focused(false);
        meters.receive(&levels(1.0));
        assert!(!meters.timer.running());
        assert_eq!(first(&meters).fill, 1.0);
        meters.set_focused(true);
        assert!(meters.timer.running());
        meters.set_focused(false);
        meters.receive(&levels(1.0));
        assert!(!meters.timer.running());
        for over in [STOPPED, capture_started(&[])] {
            meters.receive(&levels(1.0));
            meters.receive(&over);
            let still = first(&meters);
            assert_eq!((still.fill, still.hold), (0.0, 0.0), "{over:?}");
        }
        meters.set_focused(true);
        assert!(meters.timer.running());
        meters.show(false);
        meters.step();
        assert!(!meters.timer.running());
        meters.receive(&levels(1.0));
        assert!(!meters.timer.running(), "no page shows them");
    }

    #[test]
    fn a_recording_keeps_the_levels_of_the_same_capture() {
        let app = TestApp::new("meters-recording");
        let (meters, _screen) = meters(&app);
        meters.set_focused(false);
        meters.receive(&levels(1.0));
        for state in [EngineState::Recording, EngineState::ReplayArmed] {
            meters.receive(&EngineEvent::StateChanged { state });
            assert_eq!(first(&meters).fill, 1.0, "{state:?}");
        }
    }

    #[test]
    fn the_meters_fall_slowly_only_when_windows_allows_motion() {
        let app = TestApp::new("meters-motion");
        let (meters, _screen) = meters(&app);
        let fill = |level: f32| {
            meters.receive(&levels(level));
            meters.step();
            first(&meters).fill
        };
        assert_eq!(fill(1.0), 1.0);
        assert!(fill(0.1) > 0.7);
        Motion::get(&meters.ui).set_allowed(false);
        assert_eq!(fill(1.0), 1.0);
        assert!((fill(0.1) - 2.0 / 3.0).abs() < 0.001);
    }

    #[test]
    fn the_peaks_are_said_less_often_than_they_are_shown() {
        let app = TestApp::new("meters-spoken");
        let (meters, _screen) = meters(&app);
        Motion::get(&meters.ui).set_allowed(false);
        let read = || {
            let shown = Levels::get(&meters.ui);
            let first = |peaks: slint::ModelRc<SharedString>| peaks.row_data(0).expect("peak");
            (first(shown.get_peaks()), first(shown.get_spoken_peaks()))
        };
        let hear = |level: f32| {
            meters.receive(&levels(level));
            meters.step();
            read()
        };
        meters.state.borrow_mut().spoken.hurry();
        let (shown, said) = hear(0.5);
        assert_eq!(shown, said);
        let (louder, still_said) = hear(1.0);
        assert_ne!(louder, shown);
        assert_eq!(still_said, said);
        meters.receive(&STOPPED);
        meters.step();
        let (silent, said) = read();
        assert_ne!(silent, louder);
        assert_eq!(said, silent);
    }
}

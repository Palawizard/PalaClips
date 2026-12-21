use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;

use wasapi::initialize_mta;
use windows::Win32::Foundation::HWND;

use super::output::{DefaultOutputWatch, Output, Speaker};
use super::painter::has_video_processor;
use super::picture::Stage;
use super::screen::WindowScreen;
use super::sound::Outputs;
use super::state::{Event, Shared, State, Stats};
use super::{feed, picture, sound};
use crate::clock::Hns;
use crate::encode::{Size, create_playback_device};
use crate::error::{EngineError, Result};

pub struct Player {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player").finish_non_exhaustive()
    }
}

impl Player {
    pub fn open(
        path: &Path,
        window: HWND,
        gains: &[f32],
        start_secs: f64,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self> {
        let window = window.0 as isize;
        let stage = move |clip| {
            let device = create_playback_device()?;
            Ok(Stage {
                hardware: has_video_processor(&device, clip),
                screen: Box::new(WindowScreen::new(&device, HWND(window as *mut _))?),
                device,
            })
        };
        let shared = Shared::new(path, State::new(gains, start_secs), Box::new(on_event));
        Self::start(shared, stage, WindowsOutputs::new)
    }

    fn start<O: Outputs + 'static>(
        shared: Shared,
        stage: impl FnOnce(Size) -> Result<Stage> + Send + 'static,
        outputs: impl FnOnce() -> O + Send + 'static,
    ) -> Result<Self> {
        let mut player = Self {
            shared: Arc::new(shared),
            threads: Vec::new(),
        };
        player.spawn("player-file", feed::run)?;
        player.spawn("player-image", move |shared| picture::run(shared, stage))?;
        player.spawn("player-sound", move |shared| {
            sound::run(shared, &mut outputs());
        })?;
        Ok(player)
    }

    fn spawn(
        &mut self,
        name: &'static str,
        work: impl FnOnce(&Shared) + Send + 'static,
    ) -> Result<()> {
        let shared = self.shared.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _clip =
                    tracing::info_span!("lecteur", clip = %shared.clip().display()).entered();
                if catch_unwind(AssertUnwindSafe(|| work(&shared))).is_err() {
                    shared.fail(EngineError::PlaybackStopped(name));
                }
            })
            .map_err(EngineError::Io)?;
        self.threads.push(thread);
        Ok(())
    }

    pub fn play(&self) {
        self.shared.update(|state| {
            if state.ended || state.clock.position(Hns::now()) >= state.duration {
                state.seek(0.0);
            }
            state.playing = !state.failed;
        });
    }

    pub fn pause(&self) {
        self.shared.update(|state| state.playing = false);
    }

    pub fn seek(&self, secs: f64) {
        self.shared.update(|state| state.seek(secs));
    }

    pub fn set_gains(&self, gains: &[f32]) {
        self.shared.update(|state| state.set_gains(gains));
    }

    pub fn redraw(&self) {
        self.shared.update(|state| state.redraw = true);
    }

    pub fn playing(&self) -> bool {
        self.shared.lock().playing
    }

    pub fn position_secs(&self) -> f64 {
        self.shared.lock().clock.position(Hns::now())
    }

    pub fn stats(&self) -> Stats {
        self.shared.lock().stats
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.update(|state| state.closing = true);
        for thread in self.threads.drain(..) {
            let closed_by_itself = thread.thread().id() == std::thread::current().id();
            if !closed_by_itself && thread.join().is_err() {
                tracing::error!("un fil du lecteur s'est arrêté sur une erreur interne");
            }
        }
    }
}

struct WindowsOutputs {
    watch: Option<DefaultOutputWatch>,
}

impl WindowsOutputs {
    fn new() -> Self {
        if let Err(error) = initialize_mta().ok() {
            tracing::warn!(%error, "COM indisponible pour le son");
        }
        let watch = DefaultOutputWatch::new()
            .inspect_err(|error| tracing::warn!(%error, "changements de sortie audio non suivis"))
            .ok();
        Self { watch }
    }
}

impl Outputs for WindowsOutputs {
    fn open(&mut self) -> Result<Box<dyn Output>> {
        Ok(Box::new(Speaker::open()?))
    }

    fn changed(&mut self) -> bool {
        self.watch
            .as_ref()
            .is_some_and(DefaultOutputWatch::take_change)
    }
}

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_app_core::AppCore;
use palaclips_engine::events::Localized;

use super::state::Wave;
use super::{PlayerPage, on_player};
use crate::worker::{Worker, noted};

// Reading the sound of a long recording must not delay what someone asks in the meantime.
pub struct Reading {
    pub worker: Worker,
    pub cancel: Arc<AtomicBool>,
}

impl Reading {
    fn start(core: &Arc<AppCore>) -> std::io::Result<Self> {
        Ok(Self {
            worker: Worker::start(core)?,
            cancel: Arc::default(),
        })
    }
}

// The clip is held open while it is read: whoever closed it may want to move or delete it.
impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl PlayerPage {
    pub(super) fn read_waves(&self) {
        let opened = self.opened.borrow();
        if opened.as_ref().is_none_or(|opened| opened.waves.is_empty()) {
            return;
        }
        drop(opened);
        match Reading::start(&self.core) {
            Ok(reading) => {
                self.reading.replace(Some(reading));
                self.read_wave(0);
            }
            Err(error) => {
                tracing::error!(%error, "formes d'onde non lues");
                let error = Localized::new("internal_error");
                self.change(|opened| opened.waves_error = Some(error));
            }
        }
    }

    pub(super) fn retry_waves(&self) {
        self.change(|opened| opened.waves_error = None);
        self.read_waves();
    }

    fn read_wave(&self, index: usize) {
        let (opened, reading) = (self.opened.borrow(), self.reading.borrow());
        let (Some(opened), Some(reading)) = (&*opened, &*reading) else {
            return;
        };
        if index >= opened.waves.len() {
            return;
        }
        let (id, path) = (opened.id, opened.clip.path.clone());
        let (cancel, cancelled) = (reading.cancel.clone(), reading.cancel.clone());
        reading.worker.run(
            move |core| noted(core.clip_peaks(&path, index, &cancel), &path),
            move |peaks| {
                // A new reading replaced this one: its failure is no longer the one on the page.
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                on_player(id, |page| {
                    page.wave_read(index, peaks);
                    page.read_wave(index + 1);
                });
            },
        );
    }

    pub(super) fn wave_read(&self, index: usize, peaks: Result<Option<Vec<u8>>, Localized>) {
        self.change(|opened| match peaks {
            Ok(peaks) => {
                if let Some(wave) = opened.waves.get_mut(index) {
                    *wave = peaks.map_or(Wave::Missing, |peaks| {
                        let picture = self.picture(&peaks, opened.zoom);
                        Wave::Read { peaks, picture }
                    });
                }
            }
            Err(error) => opened.waves_error = Some(error),
        });
    }
}

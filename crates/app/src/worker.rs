use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use palaclips_app_core::AppCore;

use crate::app;

type Job = Box<dyn FnOnce(&AppCore) + Send>;

// A single thread, so that the answers arrive in the order of the questions.
pub struct Worker(Sender<Job>);

impl Worker {
    pub fn start(core: &Arc<AppCore>) -> std::io::Result<Self> {
        let (sender, jobs) = channel::<Job>();
        let core = core.clone();
        std::thread::Builder::new()
            .name("palaclips-window".into())
            .spawn(move || {
                for job in jobs {
                    if catch_unwind(AssertUnwindSafe(|| job(&core))).is_err() {
                        tracing::error!("un travail de la fenêtre a échoué");
                    }
                }
            })?;
        Ok(Self(sender))
    }

    pub fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&AppCore) -> T + Send + 'static,
        done: impl FnOnce(T) + Send + 'static,
    ) {
        let job: Job = Box::new(move |core| {
            let answer = work(core);
            app::on_main_thread(move || done(answer));
        });
        if self.0.send(job).is_err() {
            tracing::warn!("travail de la fenêtre refusé, son fil est arrêté");
        }
    }
}

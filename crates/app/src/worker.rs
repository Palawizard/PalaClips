use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use palaclips_app_core::AppCore;
use palaclips_engine::events::Localized;

use crate::app;

type Job = Box<dyn FnOnce(&AppCore) + Send>;

// The page shows the failure for a moment only: the log keeps what it was about.
pub fn noted<T>(answer: Result<T, Localized>, about: &str) -> Result<T, Localized> {
    answer.inspect_err(|error| {
        tracing::warn!(code = error.code, params = ?error.params, about, "demande refusée");
    })
}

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
        self.send(Box::new(move |core| {
            let answer = work(core);
            app::on_main_thread(move || done(answer));
        }));
    }

    fn send(&self, job: Job) {
        if self.0.send(job).is_err() {
            tracing::warn!("travail de la fenêtre refusé, son fil est arrêté");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use palaclips_app_core::testing::TestApp;

    use super::*;

    #[test]
    fn a_job_that_panics_does_not_stop_the_next_ones() {
        let app = TestApp::new("worker-panic");
        let worker = Worker::start(&app.core).expect("worker");
        let (sender, answers) = channel();
        worker.send(Box::new(|_| panic!("expected by the test")));
        for answer in 1..=2 {
            let sender = sender.clone();
            worker.send(Box::new(move |_| sender.send(answer).expect("answer")));
        }
        for expected in 1..=2 {
            let answer = answers.recv_timeout(Duration::from_secs(20));
            assert_eq!(answer, Ok(expected));
        }
    }
}

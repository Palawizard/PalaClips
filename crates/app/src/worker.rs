use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use palaclips_app_core::actions::about_clips;
use palaclips_app_core::clips::{Done, Trashed};
use palaclips_app_core::{AppCore, internal_error};
use palaclips_engine::events::Localized;

use crate::page::Page;
use crate::{app, window};

type Job = Box<dyn FnOnce(&AppCore) + Send>;

// The page shows the failure for a moment only: the log keeps what it was about.
pub fn noted<T>(answer: Result<T, Localized>, about: &str) -> Result<T, Localized> {
    answer.inspect_err(|error| {
        tracing::warn!(code = error.code, params = ?error.params, about, "request refused");
    })
}

pub trait Outcome {
    // Only the clips the action left aside are named: the others went well.
    fn troubles(&self, asked: &[String]) -> Vec<Localized>;
    fn failed(error: Localized) -> Self;
}

impl<T> Outcome for Result<T, Localized> {
    fn troubles(&self, asked: &[String]) -> Vec<Localized> {
        let error = self.as_ref().err();
        error
            .map(|error| about_clips(asked, error))
            .into_iter()
            .collect()
    }

    fn failed(error: Localized) -> Self {
        Err(error)
    }
}

impl Outcome for Done {
    fn troubles(&self, asked: &[String]) -> Vec<Localized> {
        let (done, refused) = self;
        let left = asked.iter().filter(|clip| !done.contains(clip));
        let left: Vec<String> = left.cloned().collect();
        let refused = refused.as_ref();
        refused
            .map(|error| about_clips(&left, error))
            .into_iter()
            .collect()
    }

    fn failed(error: Localized) -> Self {
        (Vec::new(), Some(error))
    }
}

impl Outcome for Trashed {
    // Nobody is there to answer the question about the clips without a recycle bin.
    fn troubles(&self, asked: &[String]) -> Vec<Localized> {
        let mut troubles = self.troubles_beside_the_question(asked);
        troubles.extend(self.kept_without_bin());
        troubles
    }

    fn failed(error: Localized) -> Self {
        Self {
            refused: Some(error),
            ..Self::default()
        }
    }
}

pub trait Unanswered {
    fn unanswered(error: &Localized) -> Self;
}

impl<T> Unanswered for Result<T, Localized> {
    fn unanswered(error: &Localized) -> Self {
        Err(error.clone())
    }
}

impl<T> Unanswered for Option<T> {
    fn unanswered(_: &Localized) -> Self {
        None
    }
}

impl<T> Unanswered for Vec<T> {
    fn unanswered(_: &Localized) -> Self {
        Self::new()
    }
}

impl<A: Unanswered, B: Unanswered> Unanswered for (A, B) {
    fn unanswered(error: &Localized) -> Self {
        (A::unanswered(error), B::unanswered(error))
    }
}

// The page waits for an answer: work that panics gives one too.
fn answer_of<T>(
    core: &AppCore,
    work: impl FnOnce(&AppCore) -> T,
    failed: impl FnOnce(Localized) -> T,
) -> T {
    catch_unwind(AssertUnwindSafe(|| work(core))).unwrap_or_else(|_| {
        tracing::error!("a window job panicked");
        failed(internal_error())
    })
}

pub fn tell_lost(core: &AppCore, clips: &[String], answer: &impl Outcome) {
    for trouble in answer.troubles(clips) {
        core.tell_without_a_window(&[], &trouble);
    }
}

// A single thread, so that the answers arrive in the order of the questions.
pub struct Worker(Sender<Job>);

impl Worker {
    pub fn start(core: &Arc<AppCore>) -> std::io::Result<Self> {
        let (sender, jobs) = channel::<Job>();
        let core = core.clone();
        #[cfg(test)]
        let home = crate::testing::main_thread::home();
        std::thread::Builder::new()
            .name("palaclips-window".into())
            .spawn(move || {
                #[cfg(test)]
                crate::testing::main_thread::join(home);
                for job in jobs {
                    if catch_unwind(AssertUnwindSafe(|| job(&core))).is_err() {
                        tracing::error!("a window job failed");
                    }
                }
            })?;
        Ok(Self(sender))
    }

    pub fn run<T: Unanswered + Send + 'static>(
        &self,
        work: impl FnOnce(&AppCore) -> T + Send + 'static,
        done: impl FnOnce(T) + Send + 'static,
    ) {
        self.send(Box::new(move |core| {
            let answer = answer_of(core, work, |error| T::unanswered(&error));
            app::on_main_thread(move || done(answer));
        }));
    }

    // What changes a clip may end once the window is closed, with no page left to tell a failure.
    pub fn act<T: Outcome + Send + 'static>(
        &self,
        clips: Vec<String>,
        work: impl FnOnce(&AppCore) -> T + Send + 'static,
        done: impl FnOnce(&Rc<Page>, T) + Send + 'static,
    ) {
        self.send(Box::new(move |core| {
            let answer = answer_of(core, work, T::failed);
            if !window::is_open() {
                return tell_lost(core, &clips, &answer);
            }
            app::before_leaving(move || match window::page() {
                Some(page) => done(&page, answer),
                None => {
                    if let Some(core) = app::core() {
                        tell_lost(&core, &clips, &answer);
                    }
                }
            });
        }));
    }

    pub fn wait(&self, limit: Duration) -> bool {
        let (sender, done) = channel();
        self.send(Box::new(move |_| {
            // Nobody waits any more once the limit is over.
            let _ = sender.send(());
        }));
        done.recv_timeout(limit).is_ok()
    }

    fn send(&self, job: Job) {
        if self.0.send(job).is_err() {
            tracing::warn!("window job refused, its thread is stopped");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use palaclips_app_core::testing::TestApp;

    use super::*;

    #[test]
    fn what_fails_once_the_window_is_closed_is_told_without_it() {
        let app = TestApp::new("worker-lost");
        let worker = Worker::start(&app.core).expect("worker");
        let refused = || Err::<(), _>(Localized::new("clip_unknown"));
        worker.act(
            vec!["C:/clips/a.mp4".into()],
            move |_| refused(),
            |_, _| panic!("no page is open"),
        );
        worker.act(
            Vec::new(),
            |_| Ok::<(), Localized>(()),
            |_, _| panic!("no page is open"),
        );
        let asked = vec![
            "C:/clips/done.mp4".to_owned(),
            "C:/clips/left.mp4".to_owned(),
        ];
        let done: Done = (vec![asked[0].clone()], Some(Localized::new("disk_full")));
        worker.act(asked, move |_| done, |_, _| panic!("no page is open"));
        assert!(worker.wait(Duration::from_secs(20)));
        let codes = || {
            let alerts = app.core.status().expect("status").alerts;
            let codes = alerts.iter().map(|alert| alert.text.code);
            codes.collect::<Vec<_>>()
        };
        assert_eq!(codes(), ["clip_failed", "clip_failed"]);
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(
            alerts[1].text.params["clip"], "left.mp4",
            "not the one that went well"
        );
        assert_eq!(app.shell.toasts().len(), 2);
    }

    #[test]
    fn clips_left_for_different_reasons_are_each_told_with_their_own() {
        let app = TestApp::new("worker-lost-apart");
        let asked = ["gone", "kept", "lost", "held"].map(|name| format!("C:/clips/{name}.mp4"));
        let trashed = Trashed {
            gone: vec![asked[0].clone()],
            without_bin: vec![asked[1].clone()],
            maybe_lost: vec![asked[2].clone()],
            refused: Some(Localized::new("not_recycled")),
        };
        tell_lost(&app.core, &asked, &trashed);
        let alerts = app.core.status().expect("status").alerts;
        let told = alerts.iter().map(|alert| {
            let params = &alert.text.params;
            (params["clip"].clone(), params["reason"]["code"].clone())
        });
        let expected = [
            ("lost.mp4", "clip_maybe_lost"),
            ("held.mp4", "not_recycled"),
            ("kept.mp4", "no_recycle_bin"),
        ];
        assert_eq!(
            told.collect::<Vec<_>>(),
            expected.map(|(clip, code)| (clip.into(), code.into()))
        );
    }

    #[test]
    fn the_wait_for_the_last_work_is_bounded() {
        let app = TestApp::new("worker-wait");
        let worker = Worker::start(&app.core).expect("worker");
        assert!(worker.wait(Duration::from_secs(20)));
        let (release, held) = channel::<()>();
        worker.send(Box::new(move |_| {
            let _ = held.recv_timeout(Duration::from_secs(20));
        }));
        assert!(!worker.wait(Duration::from_millis(50)));
        release.send(()).expect("release");
        assert!(worker.wait(Duration::from_secs(20)));
    }

    #[test]
    fn work_that_panics_still_answers() {
        let app = TestApp::new("worker-panic-answer");
        crate::testing::main_thread::open();
        let worker = Worker::start(&app.core).expect("worker");
        let (sender, answers) = channel();
        let asked = sender.clone();
        worker.run(
            |_| -> Result<(), Localized> { panic!("expected by the test") },
            move |answer| asked.send(answer.err()).expect("answer"),
        );
        worker.run(
            |_| -> (Vec<u8>, Option<u8>) { panic!("expected by the test") },
            move |answer| assert_eq!(answer, (Vec::new(), None)),
        );
        worker.act(
            Vec::new(),
            |_| -> Done { panic!("expected by the test") },
            move |_, _| panic!("no page is open"),
        );
        assert!(worker.wait(Duration::from_secs(20)));
        crate::testing::main_thread::run();
        let answer = answers.try_recv().expect("an answer").expect("an error");
        assert_eq!(answer.code, "internal_error");
    }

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

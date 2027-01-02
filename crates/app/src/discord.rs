use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::compress::{Asked, CompressJob};
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::alerts::NOTICE;
use palaclips_app_core::view::discord::{DiscordCopy, Started, told};
use palaclips_app_core::view::drafts::{CompressOptions, DraftRequest};
use slint::{ComponentHandle, Global, Timer};

use crate::ui::{Discord, MainWindow};
use crate::window;
use crate::wiring::{after, handler, with};
use crate::worker::{Worker, noted};

// The line that the gallery and the status page show under the clips.
pub struct DiscordLine {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    copy: RefCell<DiscordCopy>,
    timer: Timer,
}

impl DiscordLine {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>, worker: &Rc<Worker>) -> Rc<Self> {
        let line = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            copy: RefCell::default(),
            timer: Timer::default(),
        });
        let shown = Discord::get(ui);
        let asked = Rc::downgrade(&line);
        shown.on_copy(move |path| with(&asked, |line| line.start(path.into())));
        shown.on_cancel(handler(&line, |line| line.cancel()));
        line
    }

    pub fn start(&self, path: String) {
        let Some(Started { asked, cancels }) = self.copy.borrow_mut().start(&path) else {
            return;
        };
        self.timer.stop();
        self.stop(cancels);
        self.draw();
        let core = self.core.clone();
        self.worker.act(
            vec![path.clone()],
            move |_| {
                let options = CompressOptions::for_discord(core.discord_plan());
                let request = DraftRequest::whole(path.clone());
                noted(core.compress_ask(request, &options, asked), &path)
            },
            move |page, answer| {
                if let Err(error) = answer
                    && page.discord().refused(asked)
                {
                    page.fail(error);
                }
            },
        );
    }

    fn refused(&self, asked: Option<Asked>) -> bool {
        let current = self.copy.borrow_mut().refused(asked);
        self.draw();
        current
    }

    // False for a job that this line does not show, or not to its end.
    pub fn compression_moved(self: &Rc<Self>, job: &CompressJob, in_sight: bool) -> bool {
        let shows = self.copy.borrow().shows(job);
        if !shows && !self.copy.borrow().has_replaced(job) {
            return false;
        }
        let cancels = self.copy.borrow_mut().moved(job);
        self.stop(cancels);
        if !shows {
            return true;
        }
        let ends = job.is_finished();
        let failed = !job.trouble().is_empty();
        if failed {
            self.forget();
        } else {
            self.draw();
        }
        if ends && !failed {
            after(&Rc::downgrade(self), &self.timer, NOTICE, |line| {
                line.forget();
            });
        }
        !ends || (in_sight && !failed)
    }

    fn cancel(&self) {
        let id = self.copy.borrow_mut().cancel();
        self.stop(id);
    }

    fn stop(&self, job: Option<u32>) {
        if let Some(id) = job {
            self.core.compress_cancel(id);
        }
    }

    fn forget(&self) {
        self.copy.borrow_mut().forget();
        self.draw();
    }

    pub fn draw(&self) {
        let language = self.core.language();
        let shown = Discord::get(&self.ui);
        let line = self.copy.borrow().line(language);
        let running = line.as_ref().is_some_and(|line| line.running);
        // The button that had the focus goes away with the work.
        if !running && shown.get_cancel_keeps_focus() {
            shown.set_cancel_keeps_focus(false);
            let path = self.copy.borrow().path().to_owned();
            window::with_page(|page| page.focus_clip(&path));
        }
        shown.set_shown(line.is_some());
        let line = line.unwrap_or_default();
        shown.set_text(told(&line).into());
        shown.set_running(running);
        shown.set_waiting(if line.waits {
            text(language, "compress.waiting").into()
        } else {
            Default::default()
        });
        shown.set_done(line.done as f32);
        shown.set_percent(line.percent.into());
    }
}

#[cfg(test)]
mod tests;

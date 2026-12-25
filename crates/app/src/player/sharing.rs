use std::rc::Rc;

use palaclips_app_core::compress::{Asked, CompressJob};
use palaclips_app_core::view::drafts::CompressOptions;
use palaclips_app_core::view::sharing::Sharing;
use palaclips_engine::events::Localized;

use super::PlayerPage;
use super::state::{CopyOf, Opened, keep_error};
use crate::window;
use crate::worker::noted;

impl PlayerPage {
    pub fn share(&self, options: &CompressOptions, copies: bool) {
        let exporting = |opened: &Opened| opened.export.running;
        let busy = self.opened.borrow().as_ref().is_none_or(exporting);
        let Some(draft) = self.to_compress().filter(|_| !busy) else {
            return;
        };
        if self.sharing.borrow().running() {
            return;
        }
        let sharing = Sharing::started(copies);
        let asked = sharing.asked();
        self.sharing.replace(sharing);
        self.draw();
        let (core, path, options) = (self.core.clone(), draft.path.clone(), options.clone());
        let draft_path = path.clone();
        self.worker.act(
            vec![path],
            move |_| noted(core.compress_ask(draft, &options, asked), &draft_path),
            move |page, answer| {
                if let Err(error) = answer {
                    page.player().sharing_refused(asked, error);
                }
            },
        );
    }

    fn sharing_refused(&self, asked: Option<Asked>, error: Localized) {
        if self.sharing.borrow().asked() == asked {
            self.sharing.borrow_mut().refused(error);
            self.draw();
        } else {
            window::tell(vec![error]);
        }
    }

    // False for a compression that this page does not show.
    pub fn compression_moved(&self, job: &CompressJob) -> bool {
        if !self.sharing.borrow().follows(job) {
            return false;
        }
        let cancels = self.sharing.borrow_mut().moved(job);
        if let Some(id) = cancels {
            self.core.compress_cancel(id);
        }
        self.draw();
        true
    }

    pub(super) fn stop_sharing(&self) -> bool {
        if !self.sharing.borrow().running() {
            return false;
        }
        let id = self.sharing.borrow_mut().cancel();
        if let Some(id) = id {
            self.core.compress_cancel(id);
        }
        true
    }

    pub(super) fn shared(&self) -> Option<u32> {
        self.sharing.borrow().finished()
    }

    pub(super) fn show_shared(self: &Rc<Self>, id: u32) {
        self.ask(
            move |core| core.compress_reveal(id),
            |page, _, shown| {
                keep_error(&mut page.sharing.borrow_mut().error, shown);
            },
        );
    }

    pub(super) fn copy_shared(self: &Rc<Self>, id: u32) {
        self.ask(
            move |core| core.compress_copy(id),
            |page, opened, copied| page.show_copied(opened, CopyOf::Shared, copied),
        );
    }
}

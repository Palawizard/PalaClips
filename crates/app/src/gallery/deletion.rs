use std::rc::Rc;

use palaclips_app_core::clips::Trashed;
use slint::Global;

use super::GalleryPage;
use crate::ui::Gallery;
use crate::window;
use crate::wiring::handler;
use crate::worker::Outcome;

impl GalleryPage {
    pub(super) fn trashed(&self, asked: &[String], answer: Trashed) {
        self.state.borrow_mut().thrown(asked);
        let troubles = answer.troubles_beside_the_question(asked);
        if troubles.is_empty() && answer.without_bin.is_empty() {
            return;
        }
        window::tell(troubles);
        if !answer.without_bin.is_empty() {
            self.deletion.borrow_mut().add(answer.without_bin);
            self.draw_deletion();
        }
        self.load();
    }

    pub(super) fn draw_deletion(&self) {
        let shown = Gallery::get(&self.ui);
        let text = self.deletion.borrow().text(self.core.language());
        shown.set_deletion_asked(text.is_some());
        if let Some(text) = text {
            shown.set_deletion_title(text.title.into());
            shown.set_deletion_body(text.body.into());
            shown.set_deletion_warning(text.warning.into());
        }
    }

    fn keep_clips(&self) {
        self.deletion.borrow_mut().take();
        self.draw_deletion();
    }

    fn delete_for_good(&self) {
        let paths = self.deletion.borrow_mut().take();
        self.draw_deletion();
        let asked = paths.clone();
        self.change(
            paths.clone(),
            move |core| core.delete_clips_for_good(asked),
            move |page, answer| {
                window::tell(answer.troubles(&paths));
                page.load();
            },
        );
    }

    pub(super) fn connect_deletion(self: &Rc<Self>) {
        let shown = Gallery::get(&self.ui);
        shown.on_keep_clips(handler(self, |page| page.keep_clips()));
        shown.on_delete_for_good(handler(self, |page| page.delete_for_good()));
    }
}

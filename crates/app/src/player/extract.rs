use std::rc::Rc;
use std::sync::atomic::Ordering;

use palaclips_app_core::export::{ExportFinished, ExportProgress};
use palaclips_engine::events::Localized;
use slint::Global;

use super::PlayerPage;
use super::state::{CopyOf, Opened};
use crate::ui::Player as Shown;
use crate::wiring::{handler, indexed, on, with};
use crate::{app, window};

impl PlayerPage {
    pub(super) fn connect_extract(self: &Rc<Self>) {
        let shown = Shown::get(&self.ui);
        let page = Rc::downgrade(self);
        on!(shown, page, on_pick_mode, |page, index| {
            if let Some(precise) = page.models.precise.at(index) {
                page.change(|opened| opened.extract.precise = precise);
            }
        });
        on!(shown, page, on_pick_sound, |page, index| {
            if let Some(mixed) = page.models.mixed.at(index) {
                page.change(|opened| opened.extract.mixed = mixed);
            }
        });
        shown.on_toggle_exported(indexed(self, |page, index| {
            page.change(|opened| opened.extract.toggle(index, &opened.mix));
        }));
        shown.on_follow_mix(handler(self, |page| {
            page.change(|opened| opened.extract.follow_mix());
        }));
        shown.on_name_edited(handler(self, |page| {
            let name = Shown::get(&page.ui).get_extract_name();
            page.change(|opened| opened.extract.name = name.into());
        }));
        shown.on_export(handler(self, |page| {
            page.forget_the_error();
            page.export(false);
        }));
        shown.on_replace(handler(self, |page| page.ask_to_replace()));
        shown.on_keep_original(handler(self, |page| page.forget_the_question()));
        let page = Rc::downgrade(self);
        shown.on_replace_original(move |asks_again| {
            with(&page, |page| page.replace_original(asks_again));
        });
        shown.on_cancel_export(handler(self, |page| page.cancel_export()));
        shown.on_back_to_original(handler(self, |page| page.back_to_original()));
        shown.on_show_exported(handler(self, |page| {
            if let Some(id) = page.shared() {
                page.show_shared(id);
            } else if let Some(path) = page.exported() {
                page.ask(
                    move |core| core.reveal_clip(&path),
                    |_, opened, shown| {
                        opened.export.button_error = shown.err();
                    },
                );
            }
        }));
        shown.on_copy_exported(handler(self, |page| {
            if let Some(id) = page.shared() {
                page.copy_shared(id);
            } else if let Some(path) = page.exported() {
                page.ask(
                    move |core| core.copy_clip(&path),
                    |page, opened, copied| page.show_copied(opened, CopyOf::Export, copied),
                );
            }
        }));
    }

    fn exported(&self) -> Option<String> {
        let opened = self.opened.borrow();
        opened.as_ref()?.export.path.clone()
    }

    pub(super) fn works(&self) -> bool {
        let opened = self.opened.borrow();
        let exports = opened.as_ref().is_some_and(|opened| opened.export.running);
        exports || self.sharing.borrow().running()
    }

    // What is said from here on belongs to this export, and follows it to its extract.
    fn forget_the_error(&self) {
        self.change(|opened| opened.error = None);
    }

    fn ask_to_replace(self: &Rc<Self>) {
        if self.works() {
            return;
        }
        self.forget_the_error();
        if self.core.player().ask_before_replacing {
            Shown::get(&self.ui).set_replace_asked(true);
        } else {
            self.export(true);
        }
    }

    pub fn forget_the_question(&self) {
        Shown::get(&self.ui).set_replace_asked(false);
    }

    fn replace_original(self: &Rc<Self>, asks_again: bool) {
        self.forget_the_question();
        self.forget_the_error();
        if !asks_again {
            self.keep(|player| player.ask_before_replacing = false);
        }
        self.export(true);
    }

    fn export(self: &Rc<Self>, replaces: bool) {
        if self.works() {
            return;
        }
        let language = self.core.language();
        let request = {
            let mut opened = self.opened.borrow_mut();
            opened.as_mut().and_then(|opened| {
                let request = opened.export(language, replaces)?;
                Some((request, opened.export.cancelled.clone()))
            })
        };
        let Some((request, cancelled)) = request else {
            return;
        };
        self.sharing.take();
        self.draw();
        let core = self.core.clone();
        self.ask(
            move |_| {
                let id = core.start_export(request)?;
                if cancelled.load(Ordering::Relaxed) {
                    core.cancel_export(id);
                }
                Ok(id)
            },
            |page, opened, started| page.export_started(opened, started),
        );
    }

    pub(super) fn export_started(&self, opened: &mut Opened, started: Result<u32, Localized>) {
        match started {
            Err(error) => {
                tell_later(opened.export.refused(error));
            }
            Ok(id) => {
                if opened.export.cancelled.load(Ordering::Relaxed) {
                    self.core.cancel_export(id);
                }
                tell_later(opened.export.numbered(id));
                self.show_extract(opened);
            }
        }
    }

    fn cancel_export(self: &Rc<Self>) {
        if self.stop_sharing() {
            return;
        }
        self.change(|opened| {
            opened.export.cancelled.store(true, Ordering::Relaxed);
            if let Some(id) = opened.export.id {
                self.core.cancel_export(id);
            }
        });
    }

    pub fn export_moved(&self, progress: &ExportProgress) {
        let mut opened = self.opened.borrow_mut();
        let export = opened.as_mut().map(|opened| &mut opened.export);
        if let Some(export) = export.filter(|export| export.id == Some(progress.id)) {
            export.progress = progress.progress;
            drop(opened);
            self.draw();
        }
    }

    // Gives back the error of an export whose clip is closed: someone else has to tell it.
    pub fn export_finished(&self, finished: ExportFinished) -> Vec<Localized> {
        let mut borrowed = self.opened.borrow_mut();
        let Some(opened) = borrowed.as_mut() else {
            return finished.trouble();
        };
        if opened.clip.path == finished.source {
            self.take_back(opened, finished.replaced);
        }
        if !opened.export.may_be(finished.id) {
            return finished.trouble();
        }
        opened.export.ended(finished);
        self.show_extract(opened);
        drop(borrowed);
        self.draw();
        Vec::new()
    }
}

// The clip is borrowed while its export is read: the page is told once it is free.
fn tell_later(errors: impl IntoIterator<Item = Localized>) {
    let errors: Vec<Localized> = errors.into_iter().collect();
    if !errors.is_empty() {
        app::before_leaving(move || window::tell(errors));
    }
}

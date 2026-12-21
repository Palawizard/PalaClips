use std::rc::Rc;
use std::sync::atomic::Ordering;

use palaclips_app_core::export::{ExportFinished, ExportProgress};
use palaclips_engine::events::Localized;
use slint::Global;

use super::PlayerPage;
use super::state::{CopyOf, Export, Opened, keep_error};
use crate::ui::Player as Shown;
use crate::{app, window};

impl PlayerPage {
    pub(super) fn connect_extract(self: &Rc<Self>) {
        let shown = Shown::get(&self.ui);
        shown.on_pick_mode(self.picker(|page, mode| {
            page.change(|opened| opened.extract.pick_mode(mode));
        }));
        shown.on_pick_sound(self.picker(|page, sound| {
            page.change(|opened| opened.extract.pick_sound(sound));
        }));
        shown.on_toggle_exported(self.picker(|page, index| {
            page.change(|opened| opened.extract.toggle(index, &opened.mix));
        }));
        shown.on_follow_mix(self.handler(|page| {
            page.change(|opened| opened.extract.follow_mix());
        }));
        shown.on_name_edited(self.handler(|page| {
            let name = Shown::get(&page.ui).get_extract_name();
            page.change(|opened| opened.extract.name = name.into());
        }));
        shown.on_export(self.handler(|page| page.export()));
        shown.on_cancel_export(self.handler(|page| page.cancel_export()));
        shown.on_show_exported(self.handler(|page| {
            if let Some(path) = page.exported() {
                page.ask(
                    move |core| core.reveal_clip(&path),
                    |_, opened, shown| {
                        keep_error(&mut opened.export.error, shown);
                    },
                );
            }
        }));
        shown.on_copy_exported(self.handler(|page| {
            if let Some(path) = page.exported() {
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

    fn export(self: &Rc<Self>) {
        let language = self.core.language();
        let request = {
            let mut opened = self.opened.borrow_mut();
            opened.as_mut().and_then(|opened| {
                let request = opened.export(language)?;
                Some((request, opened.export.cancelled.clone()))
            })
        };
        let Some((request, cancelled)) = request else {
            return;
        };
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
                let ended = std::mem::take(&mut opened.export.ended);
                opened.export = Export {
                    error: Some(error),
                    ..Export::default()
                };
                tell_later(ended.into_iter().flat_map(ExportFinished::trouble));
            }
            Ok(id) => {
                if opened.export.cancelled.load(Ordering::Relaxed) {
                    self.core.cancel_export(id);
                }
                tell_later(opened.export.numbered(id));
            }
        }
    }

    fn cancel_export(self: &Rc<Self>) {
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
        let mut opened = self.opened.borrow_mut();
        let export = opened.as_mut().map(|opened| &mut opened.export);
        let export =
            export.filter(|export| export.running && export.id.is_none_or(|id| id == finished.id));
        let Some(export) = export else {
            return finished.trouble();
        };
        if export.id.is_some() {
            export.finish(finished);
        } else {
            export.ended.push(finished);
        }
        drop(opened);
        self.draw();
        Vec::new()
    }
}

// The clip is borrowed while its export is read: the page is told once it is free.
fn tell_later(errors: impl IntoIterator<Item = Localized>) {
    for error in errors {
        app::on_main_thread(move || match window::page() {
            Some(page) => page.fail(error),
            None => {
                if let Some(core) = app::core() {
                    core.tell_without_a_window(&[], &error);
                }
            }
        });
    }
}

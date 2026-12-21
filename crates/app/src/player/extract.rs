use std::rc::Rc;
use std::sync::atomic::Ordering;

use palaclips_app_core::export::{ExportFinished, ExportProgress};
use palaclips_app_core::view::alerts::NOTICE;
use palaclips_engine::events::Localized;
use slint::Global;

use super::PlayerPage;
use super::state::Export;
use crate::ui::Player as Shown;
use crate::{app, window};

impl PlayerPage {
    pub(super) fn connect_extract(self: &Rc<Self>) {
        let shown = Shown::get(&self.ui);
        shown.on_pick_mode(self.picker(|page, mode| {
            page.change(|opened| opened.extract.precise = mode == 1);
        }));
        shown.on_pick_sound(self.picker(|page, sound| {
            page.change(|opened| opened.extract.mixed = sound == 1);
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
                    |_, opened, shown| opened.export.error = shown.err(),
                );
            }
        }));
        shown.on_copy_exported(self.handler(|page| {
            if let Some(path) = page.exported() {
                page.ask(
                    move |core| core.copy_clip(&path),
                    |page, opened, copied| {
                        opened.export.copied = copied.is_ok();
                        opened.export.error = copied.err();
                        page.after(&page.timers.export, NOTICE, |page| {
                            page.change(|opened| opened.export.copied = false);
                        });
                    },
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
            |page, opened, started| match started {
                Err(error) => {
                    opened.export = Export {
                        error: Some(error),
                        ..Export::default()
                    }
                }
                Ok(id) => {
                    if opened.export.cancelled.load(Ordering::Relaxed) {
                        page.core.cancel_export(id);
                    }
                    for error in opened.export.numbered(id) {
                        app::on_main_thread(move || window::with_page(|page| page.fail(error)));
                    }
                }
            },
        );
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
    pub fn export_finished(&self, finished: ExportFinished) -> Option<Localized> {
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
        None
    }
}

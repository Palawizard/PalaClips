use std::rc::Rc;
use std::time::Instant;

use palaclips_app_core::view::alerts::NOTICE;
use palaclips_app_core::view::drafts::DraftRequest;
use palaclips_app_core::view::gallery::state::Renaming;
use palaclips_app_core::view::gallery::{Notice, new_name};
use palaclips_app_core::view::menu::{CardAction, all_favorites};
use palaclips_app_core::view::selection::Pick;
use palaclips_engine::events::Localized;
use palaclips_engine::library::Clip;
use slint::Global;

use super::GalleryPage;
use crate::drag;
use crate::ui::Gallery;
use crate::window;
use crate::wiring::after;
use crate::worker::{Outcome, noted};

fn compress(paths: Vec<String>) {
    let requests = paths.into_iter().map(DraftRequest::whole).collect();
    window::with_page(|page| page.compress_videos(requests));
}

impl GalleryPage {
    pub(super) fn act(self: &Rc<Self>, action: CardAction, targets: &[Clip]) {
        let Some(first) = targets.first().map(|clip| clip.path.clone()) else {
            return;
        };
        self.state.borrow_mut().forget_messages();
        let paths: Vec<String> = targets.iter().map(|clip| clip.path.clone()).collect();
        match action {
            CardAction::Open => Gallery::get(&self.ui).invoke_open(first.into()),
            CardAction::Compress => compress(paths),
            CardAction::Favorite => self.set_favorites(paths, !all_favorites(targets)),
            CardAction::Join => self.joining.open(targets.to_vec()),
            CardAction::Copy => self.copy(paths),
            CardAction::CopyForDiscord => window::with_page(|page| page.copy_for_discord(first)),
            CardAction::Reveal => self.change(
                vec![first.clone()],
                move |core| noted(core.reveal_clip(&first), &first),
                |page, done| page.finish(done.err()),
            ),
            CardAction::Rename => {
                self.state.borrow_mut().renaming = Some(Renaming {
                    path: first,
                    sent: false,
                    left: false,
                    error: None,
                });
            }
            CardAction::Select => {
                let mut state = self.state.borrow_mut();
                let index = state.focus.index;
                state.pick(index, Pick::Toggle);
            }
            CardAction::Trash => return self.trash(targets),
        }
        self.draw();
    }

    fn finish(&self, error: Option<Localized>) {
        match error {
            Some(error) => self.fail(error),
            None => self.draw(),
        }
    }

    fn set_favorites(&self, paths: Vec<String>, favorite: bool) {
        let asked = paths.clone();
        self.change(
            paths.clone(),
            move |core| core.set_clips_favorite(asked, favorite),
            move |page, answer| {
                page.state.borrow_mut().starred(&answer.0, favorite);
                page.draw();
                window::tell(answer.troubles(&paths));
            },
        );
    }

    fn copy(&self, paths: Vec<String>) {
        let count = paths.len();
        self.change(
            paths.clone(),
            move |core| noted(core.copy_clips(&paths), &paths.join(", ")),
            move |page, copied| match copied {
                Ok(()) => page.notify(Notice::Copied(count)),
                Err(error) => page.fail(error),
            },
        );
    }

    // The files are looked for away from the window, and the button may be released meanwhile.
    pub(super) fn drag(&self, index: usize) {
        let targets = self.targets(index);
        let paths: Vec<String> = targets.into_iter().map(|clip| clip.path).collect();
        self.change(
            paths.clone(),
            move |core| noted(core.clip_files(&paths), &paths.join(", ")),
            |page, files| match files {
                Ok(files) => drag::start(files),
                Err(error) => page.fail(error),
            },
        );
    }

    pub fn notify(self: &Rc<Self>, notice: Notice) {
        self.state.borrow_mut().notice = Some(notice);
        self.draw();
        self.time_the_notice();
    }

    // A notice hidden by the one about the recycle bin has its whole time once it shows.
    fn time_the_notice(self: &Rc<Self>) {
        if self.state.borrow().trash_notice.is_some() {
            self.timers.notice.stop();
            return;
        }
        after(&Rc::downgrade(self), &self.timers.notice, NOTICE, |page| {
            page.state.borrow_mut().notice = None;
            page.draw();
        });
    }

    pub fn trash_played(self: &Rc<Self>, clip: &Clip) {
        self.state.borrow_mut().focus_after_load();
        self.trash(std::slice::from_ref(clip));
    }

    fn trash(self: &Rc<Self>, targets: &[Clip]) {
        let now = Instant::now();
        let mut state = self.state.borrow_mut();
        let before = state.hide(targets, &self.calendar(), now);
        let due_at = state.trash.due_at().unwrap_or(now);
        let focus = state.focus_here();
        drop(state);
        self.throw(before);
        self.draw();
        self.give_focus(Some(focus));
        after(
            &Rc::downgrade(self),
            &self.timers.trash,
            due_at - now,
            Self::end_undo,
        );
    }

    pub fn forget_messages(&self) {
        self.state.borrow_mut().forget_messages();
        self.draw();
    }

    pub fn focus_here(&self) {
        let focus = self.state.borrow_mut().focus_here();
        self.give_focus(Some(focus));
    }

    fn end_undo(self: &Rc<Self>) {
        let shown = Gallery::get(&self.ui);
        let had_focus = shown.get_undo_keeps_focus();
        shown.set_undo_keeps_focus(false);
        let mut state = self.state.borrow_mut();
        state.trash_notice = None;
        let waited = state.trash.flush();
        let focus = had_focus.then(|| state.focus_here());
        drop(state);
        self.throw(waited);
        self.draw();
        self.time_the_notice();
        self.give_focus(focus);
    }

    pub(super) fn throw_waiting(&self) {
        self.timers.trash.stop();
        let mut state = self.state.borrow_mut();
        state.trash_notice = None;
        let waiting = state.trash.flush();
        drop(state);
        self.throw(waiting);
    }

    fn throw(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        self.state.borrow_mut().throwing(&paths);
        let asked = paths.clone();
        self.change(
            paths.clone(),
            move |core| core.trash_clips(asked),
            move |page, answer| page.trashed(&paths, answer),
        );
    }

    pub(super) fn undo(self: &Rc<Self>) {
        self.timers.trash.stop();
        Gallery::get(&self.ui).set_undo_keeps_focus(false);
        self.state.borrow_mut().undo_trash();
        self.draw();
        self.time_the_notice();
        self.load();
    }

    pub(super) fn rename(&self, name: &str, left: bool) {
        let mut state = self.state.borrow_mut();
        let Some(renaming) = &mut state.renaming else {
            return;
        };
        renaming.left = left;
        if renaming.sent {
            return;
        }
        let path = renaming.path.clone();
        let before = state.listed().iter().find(|clip| clip.path == path);
        let Some(name) = before.and_then(|clip| new_name(name, clip)) else {
            drop(state);
            return self.stop_renaming();
        };
        if let Some(renaming) = &mut state.renaming {
            renaming.sent = true;
        }
        drop(state);
        let asked = path.clone();
        self.change(
            vec![path.clone()],
            move |core| noted(core.rename_clip(&asked, &name), &asked),
            move |page, renamed| page.name_changed(&path, renamed),
        );
    }

    pub fn name_changed(&self, path: &str, renamed: Result<Clip, Localized>) {
        let mut state = self.state.borrow_mut();
        // Another name may be being typed since.
        let named = state.renaming.as_mut().filter(|now| now.path == path);
        match (renamed, named) {
            (Ok(new), named) => {
                let typed = named.is_some();
                self.pictures.renamed(path, &new.path);
                window::with_page(|page| page.clip_renamed(path, &new.path));
                state.renamed(path, new);
                drop(state);
                if typed {
                    self.stop_renaming();
                } else {
                    self.draw();
                }
            }
            // The field that would show the refusal is gone with the focus.
            (Err(error), Some(renaming)) if renaming.left => {
                state.renaming = None;
                drop(state);
                self.fail(error);
                self.load_if_late();
            }
            (Err(error), Some(renaming)) => {
                (renaming.sent, renaming.error) = (false, Some(error));
                drop(state);
                self.draw();
            }
            (Err(error), None) => {
                drop(state);
                self.fail(error);
            }
        }
    }

    pub(super) fn stop_renaming(&self) {
        let mut state = self.state.borrow_mut();
        let Some(renaming) = state.renaming.take() else {
            return;
        };
        let focus = (!renaming.left).then(|| state.focus_here());
        drop(state);
        self.draw();
        self.give_focus(focus);
        self.load_if_late();
    }
}

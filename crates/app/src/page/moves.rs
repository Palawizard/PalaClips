use std::rc::Rc;

use palaclips_app_core::notice::Opens;
use palaclips_app_core::view::destination::{Destination, View};
use palaclips_app_core::view::drafts::DraftRequest;
use palaclips_app_core::view::gallery::Notice;
use palaclips_app_core::view::menu::CardAction;
use palaclips_app_core::view::navigation::Move;
use palaclips_engine::events::Localized;
use slint::Global;

use super::leaving::LeaveAction;
use super::{Page, end_typing, place_of};
use crate::discord::DiscordLine;
use crate::player::ClipToPlay;
use crate::ui::{Modal, Shell};
use crate::window;
use crate::worker::noted;

const GONE: [&str; 2] = ["clip_unknown", "file_missing"];

impl Page {
    pub(super) fn open(&self, destination: Destination) {
        self.open_by(destination, Move::Visit);
    }

    fn open_by(&self, destination: Destination, step: Move) {
        let leaves = self.navigation.borrow().leaves_page(&destination);
        self.leave(leaves, LeaveAction::Open(destination, step));
    }

    // Up one step, or down the same way again: a clip is closed as with Escape.
    pub fn retrace(self: &Rc<Self>, step: Move) {
        if self.onboarding.is_open() || Modal::get(&self.ui).get_open() {
            return;
        }
        if step == Move::Back && self.player.is_open() {
            self.player.step_back();
            return;
        }
        let Some(there) = self.next_place(step) else {
            return;
        };
        match there.clip {
            // The clip may be the one being renamed: its new name is saved first.
            Some(_) if self.gallery.is_renaming() => end_typing(&self.ui),
            Some(path) => self.read_clip(path, step),
            None => self.open_by(there, step),
        }
    }

    // A clip on its way to the recycle bin is already gone.
    fn next_place(&self, step: Move) -> Option<Destination> {
        loop {
            let there = self.navigation.borrow().next(step).cloned()?;
            match there.clip {
                Some(clip) if self.gallery.throws_away(&clip) => self.forget(&[clip]),
                _ => return Some(there),
            }
        }
    }

    pub fn clip_turned_into(&self, path: &str) {
        self.navigation.borrow_mut().turned_into(path);
    }

    pub fn clip_renamed(&self, old: &str, new: &str) {
        self.navigation.borrow_mut().renamed(old, new);
    }

    pub fn leave_the_onboarding(&self, destination: &Destination) {
        self.go_to(destination, Move::Visit);
        Shell::get(&self.ui).set_rail_asked(true);
    }

    pub(super) fn go_to(&self, destination: &Destination, step: Move) {
        self.next_asked();
        self.player.close();
        self.navigation.borrow_mut().open(destination, step);
        let (view, section) = {
            let navigation = self.navigation.borrow();
            (navigation.view(), navigation.section())
        };
        self.settings.choose(section);
        self.settings.quality().aim(destination);
        self.show_only(Some(view));
        self.show_view(view);
    }

    pub(super) fn play(&self, found: ClipToPlay, step: Move) {
        let destination = Destination::clip(&found.clip.path);
        self.navigation.borrow_mut().open(&destination, step);
        self.show_only(None);
        self.player.open(found);
        self.show_target();
        self.show_view(View::Gallery);
    }

    pub(super) fn show_only(&self, view: Option<View>) {
        for part in self.parts() {
            if Some(part.view()) == view {
                part.show();
            } else {
                part.hide();
            }
        }
        let has_meters = matches!(view, Some(View::Status | View::Audio));
        self.meters.show(has_meters);
    }

    pub(super) fn leave_player(&self) {
        let Some(played) = self.player.path() else {
            return;
        };
        let exit = self.navigation.borrow().exit();
        let view = exit.view;
        if view == View::Gallery {
            self.gallery.focus_after_load(&played);
        }
        self.open_by(exit, Move::Back);
        if view == View::Status {
            self.status.focus_clip(&played);
        }
    }

    pub(super) fn trash_played(&self) {
        if let Some(clip) = self.player.close() {
            self.forget(std::slice::from_ref(&clip.path));
            self.open(Destination::page(View::Gallery));
            self.gallery.trash_played(&clip);
        }
    }

    pub(super) fn forget(&self, clips: &[String]) {
        self.navigation.borrow_mut().forget(clips);
    }

    pub(super) fn clip_gone(&self) {
        if let Some(clip) = self.player.discard() {
            self.open(Destination::page(View::Gallery));
            self.gallery.notify(Notice::Gone(Box::new(clip)));
        }
    }

    pub(super) fn show_view(&self, view: View) {
        let shell = Shell::get(&self.ui);
        shell.set_view_name(view.name_key().into());
        shell.set_view(place_of(view));
    }

    pub fn show_noticed(self: &Rc<Self>, opens: &Opens) {
        if self.onboarding.is_open() {
            return;
        }
        match opens {
            Opens::Status => self.open(Destination::page(View::Status)),
            Opens::Compress => self.open(Destination::page(View::Compress)),
            Opens::Clip(path) => self.open_clip(path.clone()),
        }
    }

    pub(super) fn open_clip(self: &Rc<Self>, path: String) {
        self.read_clip(path, Move::Visit);
    }

    pub(super) fn choose_recent(self: &Rc<Self>, item: usize) {
        let Some((action, path)) = self.status.chosen(item) else {
            return;
        };
        match action {
            CardAction::Copy => self.status.copy_clip(path),
            CardAction::CopyForDiscord => self.copy_for_discord(path),
            CardAction::Compress => self.compress_videos(vec![DraftRequest::whole(path)]),
            CardAction::Reveal => self.status.reveal_clip(path),
            CardAction::Open => self.open_clip(path),
            // The gallery has these in its own menu.
            CardAction::Favorite
            | CardAction::Rename
            | CardAction::Join
            | CardAction::Select
            | CardAction::Trash => {}
        }
    }

    pub fn copy_for_discord(&self, path: String) {
        self.gallery.forget_messages();
        self.status.notify(None);
        self.discord.start(path);
    }

    fn read_clip(self: &Rc<Self>, path: String, step: Move) {
        self.status.notify(None);
        let plays = self.core.player().play_on_click;
        let asked = self.next_asked();
        let read = path.clone();
        self.worker.run(
            move |core| noted(ClipToPlay::read(core, &read, plays), &read),
            move |found| window::with_page(|page| page.clip_read(asked, step, found, path)),
        );
    }

    pub(crate) fn next_asked(&self) -> u64 {
        self.asked.set(self.asked.get() + 1);
        self.asked.get()
    }

    pub(super) fn clip_read(
        &self,
        asked: u64,
        step: Move,
        found: Result<ClipToPlay, Localized>,
        path: String,
    ) {
        if asked != self.asked.get() {
            return;
        }
        // The next press goes past a clip that cannot be read, even for now.
        if let Err(error) = &found
            && if step == Move::Visit {
                GONE.contains(&error.code)
            } else {
                error.code != "library_loading"
            }
        {
            self.forget(&[path]);
        }
        self.clip_found_by(found, step);
    }

    pub(super) fn clip_found_by(&self, found: Result<ClipToPlay, Localized>, step: Move) {
        match found {
            // Asked twice, by a double click where one is enough.
            Ok(found) if self.player.shows(std::slice::from_ref(&found.clip.path)) => {}
            Ok(found) => {
                let destination = Destination::clip(&found.clip.path);
                let leaves = self.navigation.borrow().leaves_page(&destination);
                self.leave(leaves, LeaveAction::Play(Box::new(found), step));
            }
            Err(error) => self.fail(error),
        }
    }

    // Whether the gallery or the status page is there, in front of everything.
    pub(super) fn shows_the_discord_line(&self) -> bool {
        let view = self.navigation.borrow().view();
        let there = matches!(view, View::Gallery | View::Status);
        there && !self.player.is_open() && !self.onboarding.is_open()
    }

    pub fn discord(&self) -> &Rc<DiscordLine> {
        &self.discord
    }

    pub fn focus_clip(&self, path: &str) {
        if !self.shows_the_discord_line() {
            return;
        }
        if self.gallery.is_shown() {
            self.gallery.focus_here();
        } else if !self.status.focus_clip(path) {
            Shell::get(&self.ui).set_rail_asked(true);
        }
    }

    pub fn compress_videos(&self, requests: Vec<DraftRequest>) {
        self.open(Destination::page(View::Compress));
        self.compress.add(requests);
    }
}

#[cfg(test)]
mod tests;

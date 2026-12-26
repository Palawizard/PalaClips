use std::rc::Rc;

use palaclips_app_core::view::gallery::state::OpenMenu;
use palaclips_app_core::view::menu::{CardAction, card_menu};
use palaclips_app_core::view::selection::Pick;
use palaclips_engine::library::Clip;
use slint::Global;
use slint::language::KeyEvent;

use super::keys::{Command, command};
use super::{GalleryPage, scene};
use crate::ui::Gallery;
use crate::wiring::{handler, indexed, with};

impl GalleryPage {
    fn focus_card(&self, index: usize) {
        self.state.borrow_mut().took_focus(index);
        self.draw_cards(&self.calendar());
    }

    fn leave_card(&self, index: usize) {
        let mut state = self.state.borrow_mut();
        if state.focus.index == index {
            state.focus.held = false;
            Gallery::get(&self.ui).set_wants_focus(false);
        }
    }

    fn press(&self, index: usize, pick: Pick) {
        self.state.borrow_mut().pick(index, pick);
        self.draw();
    }

    fn key(self: &Rc<Self>, index: usize, event: &KeyEvent) -> bool {
        let Some(command) = command(event) else {
            return false;
        };
        match command {
            Command::Go(step, how) => {
                let focus = self.state.borrow_mut().go(step, how);
                self.draw();
                self.give_focus(focus);
            }
            Command::Unselect if self.state.borrow().selection.is_empty() => return false,
            _ if event.repeat => {}
            Command::Unselect => {
                self.state.borrow_mut().selection.clear();
                self.draw();
            }
            Command::SelectAll => {
                self.state.borrow_mut().select_all();
                self.draw();
            }
            Command::Act(action) => {
                let chosen = self.targets(index);
                let targets = action.targets(self.state.borrow().listed(), index, chosen);
                self.act(action, &targets);
            }
        }
        true
    }

    fn targets(&self, index: usize) -> Vec<Clip> {
        let state = self.state.borrow();
        state.selection.targets(state.listed(), index)
    }

    fn open_menu(&self, index: usize) {
        let mut state = self.state.borrow_mut();
        let Some(path) = state.listed().get(index).map(|clip| clip.path.clone()) else {
            return;
        };
        let selected = state.selection.has(&path);
        if !selected {
            state.pick(index, Pick::Alone);
        }
        let targets = state.selection.targets(state.listed(), index);
        let rows = card_menu(self.core.language(), &targets, selected);
        let actions = rows.iter().map(|row| row.action).collect();
        let rows = rows.into_iter().map(scene::menu_row).collect();
        self.models.menu.replace(rows);
        state.menu = Some(OpenMenu { targets, actions });
        drop(state);
        self.draw();
    }

    fn choose(self: &Rc<Self>, item: usize) {
        let menu = self.state.borrow_mut().menu.take();
        if let Some(menu) = menu
            && let Some(action) = menu.actions.get(item)
        {
            self.act(*action, &menu.targets);
        }
    }

    fn menu_closed(&self) {
        self.state.borrow_mut().menu = None;
        self.load_if_late();
    }

    fn clear_selection(&self) {
        let mut state = self.state.borrow_mut();
        state.selection.clear();
        let focus = state.focus_here();
        drop(state);
        self.draw();
        self.give_focus(Some(focus));
    }

    // Only once the page under the box can have the focus again.
    fn box_closed(&self) {
        if self.shown.get() {
            let focus = self.state.borrow_mut().focus_here();
            self.give_focus(Some(focus));
        }
    }

    fn act_on_selected(self: &Rc<Self>, action: CardAction) {
        let selected = self.state.borrow().selected();
        self.act(action, &selected);
    }

    pub(super) fn connect_cards(self: &Rc<Self>) {
        let shown = Gallery::get(&self.ui);
        shown.on_focus_card(indexed(self, |page, index| page.focus_card(index)));
        shown.on_leave_card(indexed(self, |page, index| page.leave_card(index)));
        shown.on_open_menu(indexed(self, |page, index| page.open_menu(index)));
        shown.on_choose(indexed(self, Self::choose));
        shown.on_menu_closed(handler(self, |page| page.menu_closed()));
        shown.on_toggle_favorite(indexed(self, |page, index| {
            let clip = page.state.borrow().listed().get(index).cloned();
            page.act(CardAction::Favorite, clip.as_slice());
        }));
        let page = Rc::downgrade(self);
        shown.on_press(move |index, shift, control| {
            with(&page, |page| {
                page.press(index as usize, Pick::held(shift, control))
            });
        });
        let page = Rc::downgrade(self);
        shown.on_key(move |index, event| {
            let page = page.upgrade();
            page.is_some_and(|page| page.key(index as usize, &event))
        });
        let page = Rc::downgrade(self);
        shown.on_rename(move |name| with(&page, |page| page.rename(&name, false)));
        let page = Rc::downgrade(self);
        shown.on_leave_name(move |name| with(&page, |page| page.rename(&name, true)));
        shown.on_stop_renaming(handler(self, |page| page.stop_renaming()));
        shown.on_undo(handler(self, |page| page.undo()));
        shown.on_trash(handler(self, |page| {
            page.act_on_selected(CardAction::Trash)
        }));
        shown.on_compress(handler(self, |page| {
            page.act_on_selected(CardAction::Compress);
        }));
        shown.on_box_closed(handler(self, |page| page.box_closed()));
        shown.on_clear_selection(handler(self, |page| page.clear_selection()));
    }
}

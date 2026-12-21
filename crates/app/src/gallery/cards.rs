use std::rc::Rc;

use palaclips_app_core::view::menu::{CardAction, card_menu};
use palaclips_app_core::view::selection::Pick;
use palaclips_engine::library::Clip;
use slint::Global;
use slint::language::KeyEvent;

use super::keys::{Command, command};
use super::state::OpenMenu;
use super::{GalleryPage, scene, with};
use crate::ui::{CardPress, Gallery};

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

    fn press(&self, index: usize, press: CardPress) {
        let pick = match press {
            CardPress::Alone => Pick::Alone,
            CardPress::Toggle => Pick::Toggle,
            CardPress::Range => Pick::Range,
        };
        self.state.borrow_mut().pick(index, pick);
        self.draw();
    }

    // False leaves the key to the page.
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

    fn on_card(self: &Rc<Self>, action: fn(&Rc<Self>, usize)) -> impl Fn(i32) + 'static {
        let page = Rc::downgrade(self);
        move |index| with(&page, |page| action(page, index as usize))
    }

    pub(super) fn connect_cards(self: &Rc<Self>) {
        let shown = Gallery::get(&self.ui);
        shown.on_focus_card(self.on_card(|page, index| page.focus_card(index)));
        shown.on_leave_card(self.on_card(|page, index| page.leave_card(index)));
        shown.on_open_menu(self.on_card(|page, index| page.open_menu(index)));
        shown.on_choose(self.on_card(Self::choose));
        shown.on_menu_closed(self.handler(|page| page.menu_closed()));
        shown.on_toggle_favorite(self.on_card(|page, index| {
            let clip = page.state.borrow().listed().get(index).cloned();
            page.act(CardAction::Favorite, clip.as_slice());
        }));
        let page = Rc::downgrade(self);
        shown.on_press(move |index, press| {
            with(&page, |page| page.press(index as usize, press));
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
        shown.on_stop_renaming(self.handler(|page| page.stop_renaming()));
        shown.on_undo(self.handler(|page| page.undo()));
        shown.on_trash(self.handler(|page| {
            let selected = page.state.borrow().selected();
            page.act(CardAction::Trash, &selected);
        }));
        shown.on_clear_selection(self.handler(|page| page.clear_selection()));
    }
}

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::hotkeys::{HotkeyAction, Hotkeys};
use palaclips_app_core::view::destination::Section;
use palaclips_app_core::view::settings::hotkeys::{
    ACTIONS, HotkeyField, KeyPress, Saved, Typed, field, typed,
};
use palaclips_engine::events::Localized;
use slint::{ComponentHandle, Global, SharedString};

use crate::draft::Owner;
use crate::rows::Rows;
use crate::ui::{HotkeyRow, HotkeysSettings, MainWindow};
use crate::window;
use crate::wiring::on;
use crate::worker::noted;

const OWNER: Owner = Owner::Settings(Section::Hotkeys);

#[derive(Default)]
struct State {
    listening: Option<HotkeyAction>,
    refused: Vec<(HotkeyAction, Localized)>,
}

// Everything here stays in the thread of the window, the one the shortcuts belong to.
pub struct HotkeysSection {
    ui: MainWindow,
    core: Arc<AppCore>,
    state: RefCell<State>,
    rows: Rows<HotkeyRow>,
}

// What was refused before is still at the foot of the page.
fn went_well() {
    window::with_page(|page| page.settings().draft().over(OWNER));
}

impl HotkeysSection {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>) -> Rc<Self> {
        let section = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            state: RefCell::default(),
            rows: Rows::default(),
        });
        section.connect();
        section
    }

    fn connect(self: &Rc<Self>) {
        let shown = HotkeysSettings::get(&self.ui);
        shown.set_rows(self.rows.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_listen, |section, index| {
            if let Some(action) = ACTIONS.get(index as usize) {
                section.listen(*action);
            }
        });
        on!(shown, section, on_give_up, |section, index| {
            if section.state.borrow().listening == ACTIONS.get(index as usize).copied() {
                section.give_up();
            }
        });
    }

    pub fn open(&self) {
        *self.state.borrow_mut() = State::default();
    }

    pub fn refuse(&self, action: HotkeyAction, error: Localized) {
        self.state.borrow_mut().refused.push((action, error));
    }

    // Windows would keep for itself the shortcuts that are in place.
    fn listen(&self, action: HotkeyAction) {
        let mut state = self.state.borrow_mut();
        state.listening = Some(action);
        state.refused.retain(|(refused, _)| *refused != action);
        drop(state);
        self.core.suspend_hotkeys();
        self.draw();
    }

    pub fn give_up(&self) {
        if self.state.borrow_mut().listening.take().is_some() {
            self.core.resume_hotkeys();
            self.draw();
        }
    }

    // Whether the key was meant for the shortcut, and not for the page.
    pub fn takes(&self, press: &KeyPress) -> bool {
        let Some(action) = self.state.borrow().listening else {
            return false;
        };
        match typed(press) {
            Typed::Nothing => {}
            Typed::GiveUp => self.give_up(),
            Typed::MoveOn => {
                self.give_up();
                return false;
            }
            Typed::Remove => self.save(action, None),
            Typed::Keys(keys) => self.save(action, Some(keys)),
        }
        true
    }

    fn save(&self, action: HotkeyAction, keys: Option<String>) {
        let saved = noted(self.core.set_hotkey(action, keys), OWNER.id());
        if saved.is_ok() {
            went_well();
        }
        let mut state = self.state.borrow_mut();
        state.listening = None;
        state
            .refused
            .extend(saved.err().map(|error| (action, error)));
        drop(state);
        self.draw();
    }

    pub fn restore(&self) {
        let restored = self.core.set_hotkeys(&Hotkeys::default());
        match noted(restored, OWNER.id()) {
            Ok(()) => {
                self.state.borrow_mut().refused.clear();
                went_well();
            }
            Err(error) => window::with_page(|page| page.fail_from(OWNER, error)),
        }
    }

    pub fn draw(&self) {
        let language = self.core.language();
        let saved = Saved::read(&self.core);
        let state = self.state.borrow();
        let rows = ACTIONS.map(|action| {
            let listening = state.listening == Some(action);
            let refused = state.refused.iter().find(|(refused, _)| *refused == action);
            let refused = refused.map(|(_, error)| error);
            row(
                field(language, &saved, action, listening, refused),
                listening,
            )
        });
        // The label says the keys too, and whether they are being typed.
        let told = |row: &HotkeyRow| (row.label.clone(), row.help.clone(), row.error.clone());
        self.rows.update(
            rows.into(),
            |_| (),
            |shown, wanted| told(shown) == told(wanted),
        );
        HotkeysSettings::get(&self.ui).set_conflict(!saved.unavailable.is_empty());
    }
}

fn row(field: HotkeyField, listening: bool) -> HotkeyRow {
    let keys: Vec<SharedString> = field.keys.into_iter().map(Into::into).collect();
    HotkeyRow {
        name: field.name.into(),
        label: field.label.into(),
        keys: keys.as_slice().into(),
        help: field.help.into(),
        error: field.error.into(),
        listening,
    }
}

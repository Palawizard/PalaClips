use std::rc::Rc;

use palaclips_app_core::view::menu::{CardAction, recent_menu};
use palaclips_engine::events::Localized;
use slint::language::KeyEvent;

use super::StatusPage;
use crate::drag;
use crate::gallery::keys::{Command, command};
use crate::menus;
use crate::window;
use crate::worker::noted;

impl StatusPage {
    pub(super) fn open_menu(&self, path: &str) {
        let rows = recent_menu(self.core.language());
        let actions = rows.iter().map(|row| row.action).collect();
        self.models
            .menu
            .replace(rows.into_iter().map(menus::card_row).collect());
        self.state.borrow_mut().menu = Some((path.to_owned(), actions));
    }

    pub fn chosen(&self, item: usize) -> Option<(CardAction, String)> {
        let (path, actions) = self.state.borrow_mut().menu.take()?;
        Some((*actions.get(item)?, path))
    }

    pub(super) fn clip_key(&self, path: String, event: &KeyEvent) -> bool {
        let copies = command(event) == Some(Command::Act(CardAction::Copy));
        if copies && !event.repeat {
            self.copy_clip(path);
        }
        copies
    }

    pub fn copy_clip(&self, path: String) {
        self.worker.act(
            vec![path.clone()],
            move |core| noted(core.copy_clip(&path), &path),
            |_, copied| {
                window::with_page(|page| match copied {
                    Ok(()) => page.status().notify(Some(Localized::new("clip_copied"))),
                    Err(error) => page.fail(error),
                });
            },
        );
    }

    // The file is looked for away from the window, and the button may be released meanwhile.
    pub(super) fn drag_clip(&self, path: String) {
        self.worker.act(
            vec![path.clone()],
            move |core| noted(core.clip_files(std::slice::from_ref(&path)), &path),
            |_, files| match files {
                Ok(files) => drag::start(files),
                Err(error) => window::with_page(|page| page.fail(error)),
            },
        );
    }

    pub fn reveal_clip(self: &Rc<Self>, path: String) {
        self.worker.act(
            vec![path.clone()],
            move |core| noted(core.reveal_clip(&path), &path),
            |_, shown| {
                if let Err(error) = shown {
                    window::with_page(|page| page.fail(error));
                }
            },
        );
    }
}

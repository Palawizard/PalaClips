use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::i18n::Language;
use palaclips_app_core::view::settings::updates as view;
use palaclips_engine::events::Localized;
use slint::Global;

use super::general::OWNER;
use crate::draft::PageDraft;
use crate::ui::{MainWindow, UpdateRow, Updates};
use crate::wiring::handler;
use crate::{program, updates, window};

type Ask = fn(&Arc<updates::Updates>) -> Result<(), Localized>;

pub fn connect(ui: &MainWindow, draft: &Rc<PageDraft>) {
    let asked = |ask: Ask| {
        handler(draft, move |draft| {
            draft.forget_the_messages();
            let refused = updates::current().and_then(|updates| ask(&updates).err());
            window::with_page(|page| {
                if let Some(error) = refused {
                    page.fail_from(OWNER, error);
                }
                page.settings().refresh();
            });
        })
    };
    let shown = Updates::get(ui);
    shown.on_check(asked(|updates| {
        updates.check();
        Ok(())
    }));
    shown.on_install(asked(updates::Updates::install));
}

pub fn draw(ui: &MainWindow, language: Language) {
    let state = updates::current().map(|updates| updates.shown());
    let known = state.is_some();
    let state = state.unwrap_or_default();
    let row = view::UpdateRow::new(language, program::VERSION, &state);
    let progress = row.progress.as_ref();
    Updates::get(ui).set_row(UpdateRow {
        help: row.help.into(),
        button: row.button.into(),
        installs: row.installs,
        busy: row.busy || !known,
        downloading: progress.is_some(),
        done: progress.map(|progress| progress.done).unwrap_or_default(),
        percent: progress
            .map(|progress| progress.percent.as_str())
            .unwrap_or_default()
            .into(),
        notes: row.notes.unwrap_or_default().into(),
    });
}

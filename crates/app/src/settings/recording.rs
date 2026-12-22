use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::settings::recording::{
    SplitKind, replay_help_key, split_amount, with_split_amount,
};
use slint::{ComponentHandle, Global};

use crate::draft::PageDraft;
use crate::menus::choices;
use crate::rows::Rows;
use crate::ui::{Amount, MainWindow, MenuRow, RecordingSettings};
use crate::wiring::on;

pub struct RecordingSection {
    ui: MainWindow,
    core: Arc<AppCore>,
    draft: Rc<PageDraft>,
    splits: Rows<MenuRow>,
}

impl RecordingSection {
    pub fn new(ui: &MainWindow, core: &Arc<AppCore>, draft: &Rc<PageDraft>) -> Rc<Self> {
        let section = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            draft: draft.clone(),
            splits: Rows::default(),
        });
        section.connect();
        section
    }

    fn connect(self: &Rc<Self>) {
        let shown = RecordingSettings::get(&self.ui);
        shown.set_splits(self.splits.model());
        let section = Rc::downgrade(self);
        on!(
            shown,
            section,
            on_set_include_replay,
            |section, included| {
                section
                    .draft
                    .edit(|config| config.record.include_replay = included);
            }
        );
        on!(shown, section, on_choose_split, |section, index| {
            if let Some(kind) = SplitKind::ALL.get(index as usize) {
                section.draft.edit(|config| {
                    config.record.split = kind.chosen_after(config.record.split);
                });
            }
        });
        on!(shown, section, on_set_amount, |section, amount| {
            section.draft.edit(|config| {
                config.record.split = with_split_amount(config.record.split, amount as u32);
            });
        });
    }

    pub fn draw(&self) {
        let language = self.core.language();
        let config = self.draft.config();
        let shown = RecordingSettings::get(&self.ui);
        shown.set_include_replay(config.record.include_replay);
        let help = replay_help_key(&config).map(|key| text(language, key));
        shown.set_replay_help(help.unwrap_or_default().into());
        let kind = SplitKind::of(config.record.split);
        let names = SplitKind::ALL.map(|kind| text(language, kind.name_key()));
        self.splits.replace(choices(names));
        shown.set_split(kind as i32);
        let amount = split_amount(config.record.split);
        shown.set_has_amount(amount.is_some());
        if let Some(amount) = amount {
            shown.set_amount(Amount {
                label: text(language, amount.label_key).into(),
                unit: text(language, amount.unit_key).into(),
                value: amount.value as i32,
                least: *amount.range.start() as i32,
                most: *amount.range.end() as i32,
            });
        }
    }
}

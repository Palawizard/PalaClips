use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::view::destination::Section;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::EngineEvent;
use slint::{ComponentHandle, Global};

use self::games::GamesSection;
use self::general::GeneralSection;
use self::hotkeys::HotkeysSection;
use self::quality::QualitySection;
use self::recording::RecordingSection;
use self::storage::StorageSection;
use crate::app_icons::AppIcons;
use crate::draft::{Owner, PageDraft};
use crate::estimates::changes_the_source;
use crate::ui::{MainWindow, SectionRow, Settings, SettingsPart};
use crate::window;
use crate::worker::Worker;

mod games;
mod general;
mod hotkeys;
mod quality;
mod recording;
mod storage;
#[cfg(test)]
mod tests;
mod updates;

pub struct SettingsPage {
    ui: MainWindow,
    shown: Cell<bool>,
    section: Cell<Section>,
    // One for all the sections: the window asks what to do with it before another one opens.
    draft: Rc<PageDraft>,
    quality: Rc<QualitySection>,
    recording: Rc<RecordingSection>,
    games: Rc<GamesSection>,
    hotkeys: Rc<HotkeysSection>,
    storage: Rc<StorageSection>,
    general: Rc<GeneralSection>,
}

impl SettingsPage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        icons: &Rc<AppIcons>,
    ) -> Rc<Self> {
        let section = Section::default();
        let draft = Rc::new(PageDraft::new(core, worker, Owner::Settings(section)));
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            shown: Cell::default(),
            section: Cell::new(section),
            quality: QualitySection::new(ui, core, worker, &draft),
            recording: RecordingSection::new(ui, core, &draft),
            games: GamesSection::new(ui, core, worker, icons, &draft),
            hotkeys: HotkeysSection::new(ui, core),
            storage: StorageSection::new(ui, core, worker, &draft),
            general: GeneralSection::new(ui, core, worker, &draft),
            draft,
        });
        page.connect();
        page
    }

    pub fn draft(&self) -> &PageDraft {
        &self.draft
    }

    pub fn quality(&self) -> &QualitySection {
        &self.quality
    }

    pub fn games(&self) -> &GamesSection {
        &self.games
    }

    pub fn hotkeys(&self) -> &HotkeysSection {
        &self.hotkeys
    }

    pub fn storage(&self) -> &StorageSection {
        &self.storage
    }

    pub fn general(&self) -> &GeneralSection {
        &self.general
    }

    pub fn choose(&self, section: Section) {
        self.hotkeys.give_up();
        self.section.set(section);
        self.draft.belongs_to(Owner::Settings(section));
        let shown = Settings::get(&self.ui);
        shown.set_part(part_of(section));
        shown.set_part_name(section.name_key().into());
    }

    pub fn show(&self) {
        self.shown.set(true);
        match self.section.get() {
            Section::Replay => self.quality.open(),
            Section::Games => self.games.open(),
            Section::Hotkeys => self.hotkeys.open(),
            Section::Storage => self.storage.open(),
            Section::General => self.general.open(),
            Section::Recording => {}
        }
        self.refresh();
    }

    pub fn hide(&self) {
        self.hotkeys.give_up();
        self.shown.set(false);
    }

    // An application may have been opened in the meantime.
    pub fn set_rate(&self, rate: LevelRate) {
        let listing = self.shown.get() && self.section.get() == Section::Games;
        if listing && rate == LevelRate::Focused {
            self.games.list_the_apps();
        }
    }

    pub fn receive(&self, event: &EngineEvent) {
        if changes_the_source(event) {
            self.quality.source_changed();
            self.refresh();
        }
    }

    pub fn refresh(&self) {
        if !self.shown.get() {
            return;
        }
        self.draft.draw_footer(&self.ui);
        match self.section.get() {
            Section::Replay => self.quality.draw(),
            Section::Recording => self.recording.draw(),
            Section::Games => self.games.draw(),
            Section::Hotkeys => self.hotkeys.draw(),
            Section::Storage => self.storage.draw(),
            Section::General => self.general.draw(),
        }
    }

    pub fn close(&self) {
        self.hotkeys.give_up();
        if let Some(refused) = self.storage.take_unread_refusal() {
            window::tell(vec![refused]);
        }
    }

    // The buttons leave with the bar: the focus goes back to the list of the sections.
    pub fn draft_ended(&self) {
        let shown = Settings::get(&self.ui);
        shown.set_focus_requests(shown.get_focus_requests().wrapping_add(1));
    }

    fn connect(&self) {
        let shown = Settings::get(&self.ui);
        let rows = Section::ALL.map(|section| SectionRow {
            part: part_of(section),
            name: section.name_key().into(),
        });
        shown.set_sections(rows.as_slice().into());
        self.choose(self.section.get());
    }
}

fn part_of(section: Section) -> SettingsPart {
    match section {
        Section::Replay => SettingsPart::Replay,
        Section::Recording => SettingsPart::Recording,
        Section::Games => SettingsPart::Games,
        Section::Hotkeys => SettingsPart::Hotkeys,
        Section::Storage => SettingsPart::Storage,
        Section::General => SettingsPart::General,
    }
}

pub fn section_of(part: SettingsPart) -> Section {
    match part {
        SettingsPart::Replay => Section::Replay,
        SettingsPart::Recording => Section::Recording,
        SettingsPart::Games => Section::Games,
        SettingsPart::Hotkeys => Section::Hotkeys,
        SettingsPart::Storage => Section::Storage,
        SettingsPart::General => Section::General,
    }
}

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::destination::{Destination, Section};
use palaclips_app_core::view::settings::defaults;
use palaclips_app_core::view::settings::restarts::title_key;
use palaclips_engine::EngineConfig;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::EngineEvent;
use slint::{ComponentHandle, Global, Timer, TimerMode};

use self::games::GamesSection;
use self::general::GeneralSection;
use self::hotkeys::HotkeysSection;
use self::quality::QualitySection;
use self::storage::StorageSection;
use crate::app_icons::AppIcons;
use crate::draft::{Owner, PageDraft};
use crate::estimates::changes_the_source;
use crate::ui::{MainWindow, SectionRow, Settings, SettingsPart};
use crate::window;
use crate::wiring::on;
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

const SCREENS_EVERY: Duration = Duration::from_secs(1);

pub struct SettingsPage {
    displays: Timer,
    ui: MainWindow,
    core: Arc<AppCore>,
    shown: Cell<bool>,
    section: Cell<Section>,
    // One for all the sections: the window asks what to do with it before another one opens.
    draft: Rc<PageDraft>,
    quality: Rc<QualitySection>,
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
            displays: Timer::default(),
            ui: ui.clone_strong(),
            core: core.clone(),
            shown: Cell::default(),
            section: Cell::new(section),
            quality: QualitySection::new(ui, core, worker, &draft),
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
        self.displays.stop();
        if section != Section::Hardware {
            self.quality.stop_probe();
        }
        if !matches!(section, Section::Replay | Section::Hardware) {
            self.quality.forget_what_was_lowered();
        }
        self.hotkeys.give_up();
        self.section.set(section);
        self.draft.belongs_to(Owner::Settings(section));
        let shown = Settings::get(&self.ui);
        shown.set_part(part_of(section));
        shown.set_part_name(section.name_key().into());
        shown.set_part_restarts(title_key(&Destination::settings(section)).into());
        shown.set_asks_to_restore(false);
    }

    pub fn show(&self) {
        self.shown.set(true);
        self.read_output_if_needed();
        self.follow_the_screens();
        match self.section.get() {
            Section::Replay | Section::Hardware => self.quality.open(),
            Section::Games => self.games.open(),
            Section::Hotkeys => self.hotkeys.open(),
            Section::Storage => self.storage.open(),
            Section::Playback => {}
            Section::General => self.general.open(),
        }
        self.refresh();
    }

    // Moving an unchanged window between screens does not change its video mode.
    fn follow_the_screens(&self) {
        if !self.shown.get() || self.section.get() != Section::Hardware {
            return;
        }
        let quality = Rc::downgrade(&self.quality);
        self.displays
            .start(TimerMode::Repeated, SCREENS_EVERY, move || {
                if let Some(quality) = quality.upgrade() {
                    quality.poll_output();
                }
            });
    }

    pub fn hide(&self) {
        self.displays.stop();
        self.quality.stop_probe();
        self.quality.forget_what_was_lowered();
        self.hotkeys.give_up();
        Settings::get(&self.ui).set_asks_to_restore(false);
        self.shown.set(false);
    }

    pub fn set_rate(&self, rate: LevelRate) {
        if rate == LevelRate::Off {
            self.displays.stop();
        } else if !self.displays.running() {
            self.follow_the_screens();
        }
        // An application may have been opened in the meantime.
        let listing = self.shown.get() && self.section.get() == Section::Games;
        if listing && rate == LevelRate::Focused {
            self.games.list_the_apps();
        }
    }

    pub fn receive(&self, event: &EngineEvent) {
        if changes_the_source(event) {
            self.read_output_if_needed();
            self.quality.source_changed();
            self.refresh();
        }
    }

    fn read_output_if_needed(&self) {
        if self.shown.get() && matches!(self.section.get(), Section::Replay | Section::Hardware) {
            self.quality.read_output();
        }
    }

    pub fn refresh(&self) {
        if !self.shown.get() {
            return;
        }
        self.draft.draw_footer(&self.ui);
        match self.section.get() {
            Section::Replay => self.quality.draw(),
            Section::Hardware => self.quality.draw_hardware(),
            Section::Games => self.games.draw(),
            Section::Hotkeys => self.hotkeys.draw(),
            Section::Storage => self.storage.draw(),
            Section::Playback => self.general.draw_playback(),
            Section::General => self.general.draw(),
        }
        self.offer_the_defaults();
    }

    fn offer_the_defaults(&self) {
        let section = self.section.get();
        let config = self.draft.config();
        let can_be_restored = defaults::can_be_restored(
            section,
            self.restored(section, &config) != config,
            &self.general.shown(),
            &self.core.hotkeys(),
        );
        let question = text(self.core.language(), defaults::question_key(section));
        let shown = Settings::get(&self.ui);
        shown.set_can_be_restored(can_be_restored);
        if !can_be_restored {
            shown.set_asks_to_restore(false);
        }
        shown.set_restore_question(question.into());
    }

    fn restored(&self, section: Section, config: &EngineConfig) -> EngineConfig {
        if section == Section::Hardware {
            return self.quality.restored_encoder(config);
        }
        let mut restored = defaults::restored(section, config);
        if section == Section::Replay {
            self.quality.lower_the_defaults(&mut restored, config);
        }
        restored
    }

    fn restore(&self) {
        Settings::get(&self.ui).set_asks_to_restore(false);
        self.focus_the_sections();
        let section = self.section.get();
        match section {
            Section::Hotkeys => self.hotkeys.restore(),
            Section::Storage => self.storage.restore(),
            Section::Replay
            | Section::Hardware
            | Section::Games
            | Section::Playback
            | Section::General => {
                let config = self.draft.config();
                let restored = match section {
                    Section::Hardware => self.quality.restore_the_encoder(&config),
                    _ => self.restored(section, &config),
                };
                if restored != config {
                    self.draft.change(&restored);
                }
                // Last: a config that is saved takes away what was refused before it.
                self.general.restore(section);
            }
        }
        self.refresh();
    }

    pub fn close(&self) {
        self.hotkeys.give_up();
        if let Some(refused) = self.storage.take_unread_refusal() {
            window::tell(vec![refused]);
        }
    }

    // The buttons leave with the bar: the focus goes back to the list of the sections.
    pub fn draft_ended(&self) {
        self.focus_the_sections();
    }

    fn focus_the_sections(&self) {
        let shown = Settings::get(&self.ui);
        shown.set_focus_requests(shown.get_focus_requests().wrapping_add(1));
    }

    fn connect(self: &Rc<Self>) {
        let shown = Settings::get(&self.ui);
        let rows = Section::ALL.map(|section| SectionRow {
            part: part_of(section),
            name: section.name_key().into(),
        });
        shown.set_sections(rows.as_slice().into());
        let page = Rc::downgrade(self);
        on!(shown, page, on_restore, |page| page.restore());
        self.choose(self.section.get());
    }
}

fn part_of(section: Section) -> SettingsPart {
    match section {
        Section::Replay => SettingsPart::Replay,
        Section::Hardware => SettingsPart::Hardware,
        Section::Games => SettingsPart::Games,
        Section::Hotkeys => SettingsPart::Hotkeys,
        Section::Storage => SettingsPart::Storage,
        Section::Playback => SettingsPart::Playback,
        Section::General => SettingsPart::General,
    }
}

pub fn section_of(part: SettingsPart) -> Section {
    match part {
        SettingsPart::Replay => Section::Replay,
        SettingsPart::Hardware => Section::Hardware,
        SettingsPart::Games => Section::Games,
        SettingsPart::Hotkeys => Section::Hotkeys,
        SettingsPart::Storage => Section::Storage,
        SettingsPart::Playback => Section::Playback,
        SettingsPart::General => Section::General,
    }
}

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::checks::diagnostic_file_name;
use palaclips_app_core::i18n::LanguageSetting;
use palaclips_app_core::settings::{DiscordPlan, OnClose, Opening, Theme};
use palaclips_app_core::view::choices::named;
use palaclips_app_core::view::destination::Section;
use palaclips_app_core::view::settings::defaults;
use palaclips_app_core::view::settings::general::{
    CLOSINGS, Choice, DISCORD_PLANS, LANGUAGES, OPENINGS, Preferences, THEMES, closing_key, delays,
    diagnostic_help, discord_help, discord_key, language_key, opening_key, save_all, theme_key,
};
use palaclips_engine::events::Localized;
use slint::{ComponentHandle, Global};

use super::updates;
use crate::draft::{Owner, PageDraft};
use crate::menus::Choices;
use crate::page::Page;
use crate::ui::{GeneralSettings, MainWindow, PlaybackSettings};
use crate::wiring::on;
use crate::worker::{Worker, noted};
use crate::{dialogs, window};

pub const OWNER: Owner = Owner::Settings(Section::General);

#[derive(Default)]
struct State {
    autostart: Option<bool>,
    // What was picked, shown until every save is answered.
    picked: Option<Preferences>,
    saving: u32,
    exporting: bool,
    exported: Option<String>,
}

// Holds the preferences of the playback too: they are saved the same way.
pub struct GeneralSection {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    draft: Rc<PageDraft>,
    state: RefCell<State>,
    delays: Choices<u32>,
    closings: Choices<OnClose>,
    openings: Choices<Opening>,
    plans: Choices<DiscordPlan>,
    themes: Choices<Theme>,
    languages: Choices<LanguageSetting>,
}

impl GeneralSection {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        draft: &Rc<PageDraft>,
    ) -> Rc<Self> {
        let section = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            draft: draft.clone(),
            state: RefCell::default(),
            delays: Choices::default(),
            closings: Choices::default(),
            openings: Choices::default(),
            plans: Choices::default(),
            themes: Choices::default(),
            languages: Choices::default(),
        });
        section.connect();
        section
    }

    fn connect(self: &Rc<Self>) {
        let shown = GeneralSettings::get(&self.ui);
        shown.set_delays(self.delays.model());
        shown.set_closings(self.closings.model());
        shown.set_themes(self.themes.model());
        shown.set_languages(self.languages.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_set_autostart, |section, on| section
            .choose(Choice::Autostart(on)));
        on!(shown, section, on_set_sound, |section, on| section
            .choose(Choice::Sound(on)));
        on!(shown, section, on_set_toast, |section, on| section
            .choose(Choice::Toast(on)));
        on!(shown, section, on_set_arm_on_startup, |section, arms| {
            section
                .draft
                .edit(|config| config.replay.arm_on_startup = arms);
        });
        on!(shown, section, on_set_auto_arm, |section, on| section
            .choose(Choice::AutoArm(on)));
        on!(shown, section, on_choose_delay, |section, index| {
            if let Some(delay) = section.delays.at(index) {
                section.choose(Choice::AutoArmDelay(delay));
            }
        });
        on!(shown, section, on_choose_closing, |section, index| {
            if let Some(on_close) = section.closings.at(index) {
                section.choose(Choice::OnClose(on_close));
            }
        });
        on!(shown, section, on_choose_theme, |section, index| {
            if let Some(theme) = section.themes.at(index) {
                window::apply_theme(&section.ui, theme);
                section.choose(Choice::Theme(theme));
            }
        });
        on!(shown, section, on_choose_language, |section, index| {
            if let Some(language) = section.languages.at(index) {
                section.choose(Choice::Language(language));
            }
        });
        on!(shown, section, on_export_diagnostic, |section| section
            .export());
        on!(shown, section, on_open_diagnostic, |section| section
            .open_diagnostic());
        on!(shown, section, on_reset, |section| section.reset());
        updates::connect(&self.ui, &self.draft);
        self.connect_playback();
    }

    fn connect_playback(self: &Rc<Self>) {
        let shown = PlaybackSettings::get(&self.ui);
        shown.set_openings(self.openings.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_choose_opening, |section, index| {
            if let Some(opening) = section.openings.at(index) {
                section.choose(Choice::Opening(opening));
            }
        });
        on!(shown, section, on_set_play_on_click, |section, plays| {
            section.choose(Choice::PlayOnClick(plays));
        });
        on!(
            shown,
            section,
            on_set_ask_before_replacing,
            |section, asks| {
                section.choose(Choice::AskBeforeReplacing(asks));
            }
        );
        shown.set_discord_plans(self.plans.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_choose_discord_plan, |section, index| {
            if let Some(plan) = section.plans.at(index) {
                section.choose(Choice::Discord(plan));
            }
        });
    }

    pub fn open(&self) {
        self.state.borrow_mut().exported = None;
        self.ask_windows();
    }

    fn ask_windows(&self) {
        self.worker.run(
            |core| noted(core.autostart(), OWNER.id()),
            |answer| {
                window::with_page(|page| match answer {
                    Ok(enabled) => {
                        let section = page.settings().general();
                        section.state.borrow_mut().autostart = Some(enabled);
                        section.redraw();
                    }
                    Err(error) => refused(page, error),
                });
            },
        );
    }

    pub fn shown(&self) -> Preferences {
        let state = self.state.borrow();
        let saved = || Preferences::saved(&self.core, state.autostart);
        state.picked.unwrap_or_else(saved)
    }

    fn choose(&self, choice: Choice) {
        let picked = self.shown().with(choice);
        self.state.borrow_mut().picked = Some(picked);
        self.save(
            move |core| choice.save(core),
            move |section, done| {
                if let (Choice::Autostart(enabled), true) = (choice, done) {
                    section.state.borrow_mut().autostart = Some(enabled);
                }
            },
        );
    }

    pub fn restore(&self, section: Section) {
        let choices = defaults::choices(section, &self.shown());
        if choices.is_empty() {
            return;
        }
        let picked = choices
            .iter()
            .fold(self.shown(), |shown, choice| shown.with(*choice));
        self.state.borrow_mut().picked = Some(picked);
        self.save(
            move |core| save_all(&choices, core),
            |section, _| section.ask_windows(),
        );
    }

    fn save(
        &self,
        work: impl FnOnce(&AppCore) -> Result<(), Localized> + Send + 'static,
        done: impl FnOnce(&Self, bool) + Send + 'static,
    ) {
        self.state.borrow_mut().saving += 1;
        self.draft.forget_the_messages();
        self.redraw();
        self.worker.act(
            Vec::new(),
            move |core| noted(work(core), OWNER.id()),
            |page, answer| {
                let section = page.settings().general();
                done(section, answer.is_ok());
                if let Err(error) = answer {
                    refused(page, error);
                }
                section.saved(page);
            },
        );
    }

    // What was refused goes back to what is saved, once nothing else is on its way.
    fn saved(&self, page: &Page) {
        let mut state = self.state.borrow_mut();
        state.saving -= 1;
        if state.saving > 0 {
            return;
        }
        state.picked = None;
        drop(state);
        window::apply_theme(&self.ui, self.core.theme());
        page.refresh();
    }

    fn reset(&self) {
        let core = self.core.clone();
        // Even when a step failed, the others are done.
        self.save(move |_| core.reset(), |section, _| section.ask_windows());
    }

    fn export(&self) {
        if self.state.borrow().exporting {
            return;
        }
        self.draft.forget_the_messages();
        self.state.borrow_mut().exporting = true;
        let asked = dialogs::save_archive(
            self.ui.window(),
            self.core.language(),
            &diagnostic_file_name(),
            |path| window::with_page(|page| page.settings().general().export_to(path)),
        );
        if let Err(error) = asked {
            self.state.borrow_mut().exporting = false;
            window::with_page(|page| refused(page, error));
        }
        self.redraw();
    }

    fn export_to(&self, path: Option<PathBuf>) {
        let Some(path) = path else {
            self.state.borrow_mut().exporting = false;
            return self.redraw();
        };
        self.worker.act(
            Vec::new(),
            move |core| noted(core.export_diagnostic(path), OWNER.id()),
            |page, answer| {
                let section = page.settings().general();
                section.state.borrow_mut().exporting = false;
                match answer {
                    Ok(name) => {
                        section.state.borrow_mut().exported = name;
                        page.went_well(OWNER);
                    }
                    Err(error) => refused(page, error),
                }
                section.redraw();
            },
        );
    }

    fn open_diagnostic(&self) {
        self.draft.forget_the_messages();
        self.redraw();
        self.worker.act(
            Vec::new(),
            |core| noted(core.open_diagnostic(), OWNER.id()),
            |page, answer| match answer {
                Ok(()) => page.went_well(OWNER),
                Err(error) => refused(page, error),
            },
        );
    }

    fn redraw(&self) {
        window::with_page(|page| {
            page.settings().refresh();
            page.onboarding().refresh();
        });
    }

    pub fn draw(&self) {
        let language = self.core.language();
        let preferences = self.shown();
        let shown = GeneralSettings::get(&self.ui);
        shown.set_autostart_known(preferences.autostart.is_some());
        shown.set_autostart(preferences.autostart.unwrap_or_default());
        shown.set_arm_on_startup(self.draft.config().replay.arm_on_startup);
        shown.set_sound(preferences.sound);
        shown.set_toast(preferences.toast);
        let auto_arm = preferences.auto_arm;
        shown.set_auto_arm(auto_arm.enabled);
        self.delays.offer(delays(language, auto_arm.delay_secs));
        shown.set_delay(self.delays.place(&auto_arm.delay_secs));
        self.closings.offer(named(language, &CLOSINGS, closing_key));
        shown.set_closing(self.closings.place(&preferences.on_close));
        self.themes.offer(named(language, &THEMES, theme_key));
        shown.set_theme(self.themes.place(&preferences.theme));
        self.languages
            .offer(named(language, &LANGUAGES, language_key));
        shown.set_language(self.languages.place(&preferences.language));
        let state = self.state.borrow();
        shown.set_diagnostic_help(diagnostic_help(language, state.exported.as_deref()).into());
        shown.set_exported(state.exported.is_some());
        shown.set_exporting(state.exporting);
        updates::draw(&self.ui, language);
    }

    pub fn draw_playback(&self) {
        let preferences = self.shown();
        let openings = named(self.core.language(), &OPENINGS, opening_key);
        self.openings.offer(openings);
        let shown = PlaybackSettings::get(&self.ui);
        shown.set_opening(self.openings.place(&preferences.opening));
        shown.set_play_on_click(preferences.play_on_click);
        shown.set_ask_before_replacing(preferences.ask_before_replacing);
        let plans = named(self.core.language(), &DISCORD_PLANS, discord_key);
        self.plans.offer(plans);
        shown.set_discord_plan(self.plans.place(&preferences.discord));
        shown.set_discord_help(discord_help(self.core.language()).into());
    }
}

fn refused(page: &Page, error: Localized) {
    page.fail_from(OWNER, error);
}

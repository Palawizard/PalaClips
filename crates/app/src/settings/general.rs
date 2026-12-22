use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::checks::diagnostic_file_name;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::destination::Section;
use palaclips_app_core::view::settings::general::{
    Choice, LANGUAGES, Preferences, THEMES, diagnostic_help, version_text,
};
use palaclips_engine::events::Localized;
use slint::{ComponentHandle, Global};

use crate::draft::{Owner, PageDraft};
use crate::menus::choices;
use crate::page::Page;
use crate::rows::Rows;
use crate::ui::{GeneralSettings, MainWindow, MenuRow};
use crate::wiring::on;
use crate::worker::{Worker, noted};
use crate::{dialogs, window};

const OWNER: Owner = Owner::Settings(Section::General);

#[derive(Default)]
struct State {
    autostart: Option<bool>,
    // What was picked, shown until every save is answered.
    picked: Option<Preferences>,
    saving: u32,
    exporting: bool,
    exported: Option<String>,
}

pub struct GeneralSection {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    draft: Rc<PageDraft>,
    state: RefCell<State>,
    themes: Rows<MenuRow>,
    languages: Rows<MenuRow>,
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
            themes: Rows::default(),
            languages: Rows::default(),
        });
        section.connect();
        section
    }

    fn connect(self: &Rc<Self>) {
        let shown = GeneralSettings::get(&self.ui);
        shown.set_themes(self.themes.model());
        shown.set_languages(self.languages.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_set_autostart, |section, on| section
            .choose(Choice::Autostart(on)));
        on!(shown, section, on_set_sound, |section, on| section
            .choose(Choice::Sound(on)));
        on!(shown, section, on_set_toast, |section, on| section
            .choose(Choice::Toast(on)));
        on!(shown, section, on_set_full_mix_muted, |section, muted| {
            section.choose(Choice::FullMixMuted(muted));
        });
        on!(shown, section, on_set_play_on_click, |section, plays| {
            section.choose(Choice::PlayOnClick(plays));
        });
        on!(shown, section, on_set_arm_on_startup, |section, arms| {
            section
                .draft
                .edit(|config| config.replay.arm_on_startup = arms);
        });
        on!(shown, section, on_choose_theme, |section, index| {
            if let Some((theme, _)) = THEMES.get(index as usize) {
                window::apply_theme(&section.ui, *theme);
                section.choose(Choice::Theme(*theme));
            }
        });
        on!(shown, section, on_choose_language, |section, index| {
            if let Some((language, _)) = LANGUAGES.get(index as usize) {
                section.choose(Choice::Language(*language));
            }
        });
        on!(shown, section, on_export_diagnostic, |section| section
            .export());
        on!(shown, section, on_open_diagnostic, |section| section
            .open_diagnostic());
        on!(shown, section, on_reset, |section| section.reset());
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

    fn shown(&self) -> Preferences {
        let state = self.state.borrow();
        let saved = || Preferences::saved(&self.core, state.autostart);
        state.picked.unwrap_or_else(saved)
    }

    fn choose(&self, choice: Choice) {
        let picked = self.shown().with(choice);
        self.state.borrow_mut().picked = Some(picked);
        self.save(
            move |core| choice.save(core),
            move |section| {
                if let Choice::Autostart(enabled) = choice {
                    section.state.borrow_mut().autostart = Some(enabled);
                }
            },
        );
    }

    fn save(
        &self,
        work: impl FnOnce(&AppCore) -> Result<(), Localized> + Send + 'static,
        saved: impl FnOnce(&Self) + Send + 'static,
    ) {
        self.state.borrow_mut().saving += 1;
        self.draft.forget_the_messages();
        self.redraw();
        self.worker.act(
            Vec::new(),
            move |core| noted(work(core), OWNER.id()),
            |page, answer| {
                let section = page.settings().general();
                match answer {
                    Ok(()) => saved(section),
                    Err(error) => refused(page, error),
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
        self.save(move |_| core.reset(), Self::ask_windows);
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
            move |core| noted(core.export_diagnostic(path, &[]), OWNER.id()),
            |page, answer| {
                let section = page.settings().general();
                section.state.borrow_mut().exporting = false;
                match answer {
                    Ok(name) => section.state.borrow_mut().exported = name,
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
            |page, answer| {
                if let Err(error) = answer {
                    refused(page, error);
                }
            },
        );
    }

    fn redraw(&self) {
        window::with_page(|page| page.settings().refresh());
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
        shown.set_full_mix_muted(preferences.full_mix_muted);
        shown.set_play_on_click(preferences.play_on_click);
        let name = |key: &str| text(language, key);
        self.themes
            .replace(choices(THEMES.map(|(_, key)| name(key))));
        let themes = THEMES.iter();
        shown.set_theme(place(themes.map(|(theme, _)| *theme), preferences.theme));
        self.languages
            .replace(choices(LANGUAGES.map(|(_, key)| name(key))));
        let languages = LANGUAGES.iter();
        let languages = languages.map(|(language, _)| *language);
        shown.set_language(place(languages, preferences.language));
        shown.set_version(version_text(language, env!("CARGO_PKG_VERSION")).into());
        let state = self.state.borrow();
        shown.set_diagnostic_help(diagnostic_help(language, state.exported.as_deref()).into());
        shown.set_exported(state.exported.is_some());
        shown.set_exporting(state.exporting);
    }
}

fn refused(page: &Page, error: Localized) {
    page.refused(OWNER, error);
}

fn place<T: PartialEq>(mut known: impl Iterator<Item = T>, wanted: T) -> i32 {
    let found = known.position(|known| known == wanted);
    found.map_or(-1, |index| index as i32)
}

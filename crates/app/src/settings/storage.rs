use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::library::QuotaPreview;
use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::destination::Section;
use palaclips_app_core::view::format::UNKNOWN;
use palaclips_app_core::view::refusals::Refusals;
use palaclips_app_core::view::settings::storage::{
    DEFAULT_QUOTA_GB, NameChoice, field_label, free_text, game_folders, name_choice, quota_question,
};
use palaclips_engine::config::QUOTA_GB;
use palaclips_engine::events::Localized;
use slint::{ComponentHandle, Global, SharedString};

use crate::draft::{Owner, PageDraft};
use crate::page::Page;
use crate::rows::Rows;
use crate::ui::{Amount, GameFolder, MainWindow, StorageSettings};
use crate::wiring::on;
use crate::worker::{Worker, noted};
use crate::{dialogs, window};

const OWNER: Owner = Owner::Settings(Section::Storage);

// Not saved yet: what it would delete is read first, then agreed to.
struct AskedQuota {
    quota_gb: u32,
    preview: Option<QuotaPreview>,
}

#[derive(Default)]
struct State {
    disk: Option<StorageStatus>,
    picking: bool,
    quota: Option<AskedQuota>,
    // The last quota asked for: an answer about an older one is not used.
    asked: u64,
    // The last folder chosen: only its refusal is told.
    chosen: u64,
    games: Vec<String>,
    refused_names: Refusals<Localized>,
}

pub struct StorageSection {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    draft: Rc<PageDraft>,
    state: RefCell<State>,
    games: Rows<GameFolder>,
    started: Instant,
}

impl StorageSection {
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
            games: Rows::default(),
            started: Instant::now(),
        });
        section.connect();
        section
    }

    fn connect(self: &Rc<Self>) {
        let shown = StorageSettings::get(&self.ui);
        shown.set_games(self.games.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_change_folder, |section| section
            .change_folder());
        on!(shown, section, on_open_folder, |section| section
            .open_folder());
        on!(shown, section, on_limit, |section, limits| section
            .ask_quota(limits.then_some(DEFAULT_QUOTA_GB)));
        on!(shown, section, on_set_quota, |section, quota| section
            .ask_quota(Some(quota as u32)));
        on!(shown, section, on_apply_quota, |section| section
            .end_question(true));
        on!(shown, section, on_give_up_quota, |section| section
            .end_question(false));
        on!(shown, section, on_rename, |section, exe, typed| section
            .rename(&exe, &typed));
        on!(shown, section, on_name_edited, |section, exe| section
            .name_edited(&exe));
    }

    pub fn open(&self) {
        let mut state = self.state.borrow_mut();
        state.quota.take_if(|asked| asked.preview.is_some());
        state.games.clear();
        state.refused_names = Refusals::default();
        drop(state);
        self.ask_the_disk();
    }

    fn ask_the_disk(&self) {
        self.worker.run(
            |core| noted(core.storage_status(), "disk of the clips"),
            |answer| {
                window::with_page(|page| {
                    let section = page.settings().storage();
                    section.state.borrow_mut().disk = answer.ok();
                    section.redraw();
                });
            },
        );
    }

    fn change_folder(self: &Rc<Self>) {
        if self.state.borrow().picking {
            return;
        }
        self.draft.forget_the_messages();
        self.state.borrow_mut().picking = true;
        let section = Rc::downgrade(self);
        let asked = dialogs::pick_folder(
            self.ui.window(),
            self.core.language(),
            "dialog.clipsDir",
            self.core.clips_root().ok().as_deref(),
            move |folder| {
                if let Some(section) = section.upgrade() {
                    section.folder_picked(folder);
                }
            },
        );
        if let Err(error) = asked {
            self.state.borrow_mut().picking = false;
            window::with_page(|page| page.fail_from(OWNER, error));
        }
        self.redraw();
    }

    fn folder_picked(&self, folder: Option<PathBuf>) {
        self.state.borrow_mut().picking = false;
        if let Some(folder) = folder {
            self.move_to(folder);
        }
    }

    fn move_to(&self, folder: PathBuf) {
        self.change_place(move |core| core.move_clips_dir(&folder));
    }

    pub fn restore(&self) {
        self.draft.forget_the_messages();
        self.state.borrow_mut().refused_names = Refusals::default();
        self.change_place(AppCore::restore_storage);
    }

    // Saved by the worker too: the window may be closed before a slow disk answers.
    fn change_place(
        &self,
        change: impl FnOnce(&Arc<AppCore>) -> Result<(), Localized> + Send + 'static,
    ) {
        let mut state = self.state.borrow_mut();
        state.chosen += 1;
        let (number, asked) = (state.chosen, state.asked);
        drop(state);
        let core = self.core.clone();
        self.worker.act(
            Vec::new(),
            move |_| noted(change(&core), OWNER.id()),
            move |page, answer| {
                let section = page.settings().storage();
                match answer {
                    Ok(()) => section.moved(asked),
                    Err(error) => section.not_moved(page, number, error),
                }
            },
        );
    }

    fn moved(&self, asked: u64) {
        let mut state = self.state.borrow_mut();
        // What this quota would delete was read in the other folder.
        if state.asked == asked {
            state.asked += 1;
            state.quota = None;
        }
        drop(state);
        self.redraw();
        self.ask_the_disk();
    }

    fn not_moved(&self, page: &Page, number: u64, error: Localized) {
        if number >= self.state.borrow().chosen {
            page.fail_from(OWNER, error);
        }
    }

    fn open_folder(&self) {
        self.draft.forget_the_messages();
        self.redraw();
        self.worker.act(
            Vec::new(),
            |core| noted(core.open_clips_dir(), OWNER.id()),
            |page, answer| {
                if let Err(error) = answer {
                    page.fail_from(OWNER, error);
                }
            },
        );
    }

    pub fn ask_quota(&self, quota_gb: Option<u32>) {
        self.draft.forget_the_messages();
        let mut state = self.state.borrow_mut();
        state.asked += 1;
        let number = state.asked;
        state.quota = quota_gb.map(|quota_gb| AskedQuota {
            quota_gb,
            preview: None,
        });
        drop(state);
        let Some(quota_gb) = quota_gb else {
            return self.save_quota(None);
        };
        self.redraw();
        self.worker.act(
            Vec::new(),
            move |core| noted(core.quota_preview(quota_gb), OWNER.id()),
            move |page, answer| {
                page.settings()
                    .storage()
                    .previewed(page, number, quota_gb, answer);
            },
        );
    }

    fn previewed(
        &self,
        page: &Page,
        number: u64,
        quota_gb: u32,
        answer: Result<QuotaPreview, Localized>,
    ) {
        if number != self.state.borrow().asked {
            return;
        }
        match answer {
            Ok(preview) if preview.deleted.is_empty() => return self.save_quota(Some(quota_gb)),
            Ok(preview) => {
                self.state.borrow_mut().quota = Some(AskedQuota {
                    quota_gb,
                    preview: Some(preview),
                });
            }
            Err(error) => {
                self.state.borrow_mut().quota = None;
                page.fail_from(OWNER, error);
            }
        }
        self.redraw();
    }

    fn end_question(&self, applies: bool) {
        let asked = self.state.borrow_mut().quota.take();
        match asked {
            Some(asked) if applies => self.save_quota(Some(asked.quota_gb)),
            _ => self.redraw(),
        }
        let shown = StorageSettings::get(&self.ui);
        shown.set_quota_requests(shown.get_quota_requests().wrapping_add(1));
    }

    fn save_quota(&self, quota_gb: Option<u32>) {
        self.state.borrow_mut().quota = None;
        self.draft.edit(|config| config.storage.quota_gb = quota_gb);
        self.ask_the_disk();
    }

    fn rename(&self, exe: &str, typed: &str) -> SharedString {
        let storage = self.draft.config().storage;
        let shown = match name_choice(&storage, exe, typed) {
            NameChoice::Keep => {
                let saved = storage.game_names.get(exe);
                self.name_edited(exe);
                saved.map_or_else(|| typed.to_owned(), String::clone)
            }
            NameChoice::Refused(refused) => {
                let now_ms = self.now_ms();
                let mut state = self.state.borrow_mut();
                state.refused_names.refuse(exe, refused, now_ms);
                drop(state);
                self.redraw();
                typed.to_owned()
            }
            NameChoice::Rename(name) => {
                self.state.borrow_mut().refused_names.forget(exe);
                self.draft.edit(|config| {
                    let names = &mut config.storage.game_names;
                    names.insert(exe.to_owned(), name.clone());
                });
                name
            }
        };
        shown.into()
    }

    fn name_edited(&self, exe: &str) {
        let was_refused = self.state.borrow_mut().refused_names.forget(exe);
        if was_refused {
            self.redraw();
        }
    }

    pub fn take_unread_refusal(&self) -> Option<Localized> {
        let mut state = self.state.borrow_mut();
        state.refused_names.take_unread(self.now_ms()).cloned()
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn redraw(&self) {
        window::with_page(|page| page.settings().refresh());
    }

    pub fn draw(&self) {
        let language = self.core.language();
        let storage = self.draft.config().storage;
        let shown = StorageSettings::get(&self.ui);
        let mut state = self.state.borrow_mut();
        let folder = self.core.clips_root().ok();
        let folder = folder.map(|folder| folder.to_string_lossy().into_owned());
        // The space of the folder shown before says nothing of this one.
        let disk = state.disk.as_ref();
        let disk = disk.filter(|disk| Some(&disk.clips_dir) == folder.as_ref());
        let free = disk.map(|disk| free_text(language, disk));
        shown.set_free_space(free.unwrap_or_default().into());
        shown.set_folder(folder.unwrap_or_else(|| UNKNOWN.to_owned()).into());

        let asked = state.quota.as_ref();
        let quota = asked.map(|asked| asked.quota_gb).or(storage.quota_gb);
        shown.set_has_quota(quota.is_some());
        if let Some(quota) = quota {
            shown.set_quota(Amount {
                label: text(language, "settings.storage.quotaLabel").into(),
                unit: text(language, "units.gbUnit").into(),
                value: quota as i32,
                least: *QUOTA_GB.start() as i32,
                most: *QUOTA_GB.end() as i32,
            });
        }
        let preview = asked.and_then(|asked| asked.preview.as_ref());
        let question = preview.and_then(|preview| quota_question(language, preview));
        shown.set_quota_question(question.unwrap_or_default().into());

        let games = game_folders(&storage, &state.games);
        state.games = games.iter().map(|game| game.exe.clone()).collect();
        let rows = games.into_iter().map(|game| {
            let refused = state.refused_names.get(&game.exe);
            let refused = refused.map(|refused| message(language, refused));
            GameFolder {
                label: field_label(language, &game.exe).into(),
                exe: game.exe.into(),
                name: game.name.into(),
                error: refused.unwrap_or_default().into(),
            }
        });
        self.games
            .update(rows.collect(), |game| game.exe.clone(), GameFolder::eq);
    }
}

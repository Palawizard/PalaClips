use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::system::PickedApp;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::apps::OpenApps;
use palaclips_app_core::view::destination::Section;
use palaclips_app_core::view::games::{GameRole, with_role};
use palaclips_app_core::view::settings::games::{AppLabels, Lists, ROLES, help_text, labels};
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::events::Localized;
use palaclips_engine::sources::AppSession;
use slint::{ComponentHandle, Global, SharedString};

use crate::app_browser::AppBrowser;
use crate::app_icons::AppIcons;
use crate::draft::{Owner, PageDraft};
use crate::menus::choices;
use crate::page::Page;
use crate::rows::Rows;
use crate::ui::{GamesSettings, ListedApp, MainWindow, MenuRow, OtherApp};
use crate::wiring::on;
use crate::worker::{Worker, noted};
use crate::{desktop, window};

const OWNER: Owner = Owner::Settings(Section::Games);

#[derive(Default)]
struct State {
    apps: OpenApps,
    refusal: Option<Localized>,
}

pub struct GamesSection {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    icons: Rc<AppIcons>,
    draft: Rc<PageDraft>,
    browser: Rc<AppBrowser>,
    state: RefCell<State>,
    roles: Rows<MenuRow>,
    listed: Rows<ListedApp>,
    others: Rows<OtherApp>,
}

impl GamesSection {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        icons: &Rc<AppIcons>,
        draft: &Rc<PageDraft>,
    ) -> Rc<Self> {
        let section = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            icons: icons.clone(),
            draft: draft.clone(),
            browser: AppBrowser::new(ui, core, worker, |page, answer| {
                page.settings().games().picked(page, answer);
            }),
            state: RefCell::default(),
            roles: Rows::default(),
            listed: Rows::default(),
            others: Rows::default(),
        });
        section.connect();
        section
    }

    fn connect(self: &Rc<Self>) {
        let shown = GamesSettings::get(&self.ui);
        shown.set_roles(self.roles.model());
        shown.set_listed(self.listed.model());
        shown.set_others(self.others.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_choose_role, |section, exe, index| {
            if let Some((role, _)) = ROLES.get(index as usize) {
                section.set_role(&exe, Some(*role));
            }
        });
        on!(shown, section, on_mark, |section, exe| section
            .move_to(&exe, Some(GameRole::Always)));
        on!(shown, section, on_ignore, |section, exe| section
            .move_to(&exe, Some(GameRole::Ignored)));
        on!(shown, section, on_remove, |section, exe| section
            .move_to(&exe, None));
        on!(shown, section, on_searched, |section| section.redraw());
        on!(shown, section, on_browse, |section| section.browse());
    }

    pub fn open(&self) {
        self.state.borrow_mut().refusal = None;
        let shown = GamesSettings::get(&self.ui);
        shown.set_search(SharedString::default());
        shown.set_moved(SharedString::default());
        self.list_the_apps();
    }

    pub fn list_the_apps(&self) {
        self.worker.run(
            |_| {
                let sessions = noted(desktop::sessions(), "applis qui jouent un son");
                (sessions, noted(desktop::targets(), "fenêtres"))
            },
            |answers| window::with_page(|page| page.settings().games().apps_listed(answers)),
        );
    }

    pub fn apps_listed(
        &self,
        (sessions, windows): (
            Result<Vec<AppSession>, Localized>,
            Result<Vec<TargetInfo>, Localized>,
        ),
    ) {
        let mut state = self.state.borrow_mut();
        state.apps.sessions.answered(sessions);
        state.apps.windows.answered(windows);
        drop(state);
        self.redraw();
    }

    fn set_role(&self, exe: &str, role: Option<GameRole>) {
        self.state.borrow_mut().refusal = None;
        self.draft
            .edit(|config| config.games = with_role(&config.games, exe, role));
    }

    // The buttons leave with the row: the focus follows the application to the other list.
    fn move_to(&self, exe: &str, role: Option<GameRole>) {
        let shown = GamesSettings::get(&self.ui);
        shown.set_moved(exe.to_lowercase().into());
        self.set_role(exe, role);
        // A closed application is only known by the list it left, and the search may hide another one.
        if !self.lists().shows(exe) {
            shown.set_moved(SharedString::default());
            shown.set_list_requests(shown.get_list_requests().wrapping_add(1));
        }
    }

    fn lists(&self) -> Lists {
        let search = GamesSettings::get(&self.ui).get_search();
        Lists::of(&self.draft.config(), &self.state.borrow().apps, &search)
    }

    fn browse(&self) {
        self.state.borrow_mut().refusal = None;
        self.redraw();
        if let Err(error) = self.browser.ask() {
            self.refuse(error);
        }
    }

    pub fn picked(&self, page: &Page, answer: Result<PickedApp, Localized>) {
        let refusal = match answer {
            Ok(app) => match self.lists().already_listed(&app.exe_name) {
                Some(refusal) => refusal,
                None => return self.move_to(&app.exe_name, Some(GameRole::Always)),
            },
            Err(error) => error,
        };
        if page.is_in_front(OWNER) {
            self.refuse(refusal);
        } else {
            page.refused(OWNER, refusal);
        }
    }

    fn refuse(&self, refusal: Localized) {
        self.state.borrow_mut().refusal = Some(refusal);
        self.redraw();
    }

    fn redraw(&self) {
        window::with_page(|page| page.settings().refresh());
    }

    pub fn draw(&self) {
        let language = self.core.language();
        let config = self.draft.config();
        let shown = GamesSettings::get(&self.ui);
        let lists = self.lists();
        for app in lists.apps() {
            if let Some(process_id) = app.process_id {
                self.icons.ask(&app.exe, process_id);
            }
        }
        shown.set_help(help_text(language, &config.capture).into());
        self.roles
            .replace(choices(ROLES.map(|(_, key)| text(language, key))));
        let place = |role| ROLES.iter().position(|(listed, _)| *listed == role);
        let listed = lists.listed.iter().map(|(app, role)| {
            let AppLabels {
                app: label,
                role: role_label,
                remove,
                ..
            } = labels(language, app);
            ListedApp {
                key: app.exe.to_lowercase().into(),
                exe: app.exe.as_str().into(),
                name: app.name.as_str().into(),
                label: label.into(),
                picture: self.icons.get(&app.exe),
                role: place(*role).unwrap_or_default() as i32,
                role_label: role_label.into(),
                remove_label: remove.into(),
            }
        });
        self.listed
            .update(listed.collect(), |app| app.key.clone(), ListedApp::eq);
        let others = lists.others.iter().map(|app| {
            let labels = labels(language, app);
            OtherApp {
                key: app.exe.to_lowercase().into(),
                exe: app.exe.as_str().into(),
                name: app.name.as_str().into(),
                label: labels.app.into(),
                picture: self.icons.get(&app.exe),
                mark_label: labels.mark.into(),
                ignore_label: labels.ignore.into(),
            }
        });
        self.others
            .update(others.collect(), |app| app.key.clone(), OtherApp::eq);
        let state = self.state.borrow();
        shown.set_apps_error(state.apps.error_text(language).into());
        let refusal = state.refusal.as_ref();
        let refusal = refusal.map(|refusal| message(language, refusal));
        shown.set_browse_error(refusal.unwrap_or_default().into());
        let search = shown.get_search();
        let nothing = state
            .apps
            .nothing_text(language, &search, lists.others.len());
        shown.set_nothing(nothing.into());
    }
}

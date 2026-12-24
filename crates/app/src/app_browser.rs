use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::system::PickedApp;
use palaclips_engine::events::Localized;
use slint::ComponentHandle;

use crate::page::Page;
use crate::ui::MainWindow;
use crate::worker::{Worker, noted};
use crate::{dialogs, window};

pub type Picked = fn(&Page, Result<PickedApp, Localized>);

// Asks for the file of an application that is not open, once at a time.
pub struct AppBrowser {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    asking: Cell<bool>,
    picked: Picked,
}

impl AppBrowser {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        picked: Picked,
    ) -> Rc<Self> {
        Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            asking: Cell::default(),
            picked,
        })
    }

    pub fn ask(self: &Rc<Self>) -> Result<(), Localized> {
        if self.asking.replace(true) {
            return Ok(());
        }
        let browser = self.clone();
        let asked =
            dialogs::pick_application(self.ui.window(), self.core.language(), move |file| {
                browser.answered(file.as_deref());
            });
        asked.inspect_err(|_| self.asking.set(false))
    }

    // The name of an application is read from its file, which may be on a slow disk.
    fn answered(&self, path: Option<&Path>) {
        self.asking.set(false);
        let Some(path) = path.map(Path::to_owned) else {
            // The picker answers the same when it is cancelled and when it breaks.
            tracing::info!("aucune appli choisie dans le sélecteur de fichier");
            return;
        };
        let picked = self.picked;
        self.worker.run(
            move |_| noted(PickedApp::at(&path), "appli choisie"),
            move |answer| window::with_page(|page| picked(page, answer)),
        );
    }
}

use std::path::{Path, PathBuf};

use palaclips_app_core::i18n::Language;
use palaclips_engine::events::Localized;

pub use self::shown::{pick_application, pick_folder, save_archive};

// Above the window, which waits for the answer.
#[cfg(not(test))]
mod shown {
    use palaclips_app_core::i18n::text;
    use palaclips_app_core::internal_error;
    use rfd::{AsyncFileDialog, FileHandle};
    use slint::winit_030::WinitWindowAccessor;

    use super::*;

    pub fn pick_application(
        window: &slint::Window,
        language: Language,
        done: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Result<(), Localized> {
        let dialog = AsyncFileDialog::new()
            .set_title(text(language, "dialog.pickApp"))
            .add_filter(text(language, "dialog.applications"), &["exe"]);
        ask(above(window, dialog).pick_file(), done)
    }

    pub fn pick_folder(
        window: &slint::Window,
        language: Language,
        from: Option<&Path>,
        done: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Result<(), Localized> {
        let mut dialog = AsyncFileDialog::new()
            .set_title(text(language, "dialog.clipsDir"))
            .set_can_create_directories(true);
        if let Some(from) = from {
            dialog = dialog.set_directory(from);
        }
        ask(above(window, dialog).pick_folder(), done)
    }

    pub fn save_archive(
        window: &slint::Window,
        language: Language,
        name: &str,
        done: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Result<(), Localized> {
        let dialog = AsyncFileDialog::new()
            .set_title(text(language, "dialog.diagnostic"))
            .set_file_name(name)
            .add_filter("Zip", &["zip"]);
        ask(above(window, dialog).save_file(), done)
    }

    fn above(window: &slint::Window, dialog: AsyncFileDialog) -> AsyncFileDialog {
        window
            .with_winit_window(|parent| dialog.clone().set_parent(parent))
            .unwrap_or(dialog)
    }

    fn ask(
        answer: impl Future<Output = Option<FileHandle>> + 'static,
        done: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Result<(), Localized> {
        let asked = slint::spawn_local(async move {
            done(answer.await.map(|file| file.path().to_owned()));
        });
        asked.map(|_| ()).map_err(|error| {
            tracing::warn!(%error, "sélecteur de fichier impossible à ouvrir");
            internal_error()
        })
    }
}

#[cfg(test)]
thread_local! {
    pub static PICKED: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    pub static REFUSED: std::cell::RefCell<Option<Localized>> = const { std::cell::RefCell::new(None) };
}

// A test opens nothing on the desktop it runs on.
#[cfg(test)]
mod shown {
    use super::*;

    pub fn pick_application(
        _: &slint::Window,
        _: Language,
        done: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Result<(), Localized> {
        answer(done)
    }

    pub fn pick_folder(
        _: &slint::Window,
        _: Language,
        _: Option<&Path>,
        done: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Result<(), Localized> {
        answer(done)
    }

    pub fn save_archive(
        _: &slint::Window,
        _: Language,
        name: &str,
        done: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Result<(), Localized> {
        answer(|folder| done(folder.map(|folder| folder.join(name))))
    }

    fn answer(done: impl FnOnce(Option<PathBuf>)) -> Result<(), Localized> {
        REFUSED.take().map_or(Ok(()), Err)?;
        done(PICKED.take());
        Ok(())
    }
}

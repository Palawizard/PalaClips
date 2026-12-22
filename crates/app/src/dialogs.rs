use std::path::PathBuf;

use palaclips_app_core::i18n::Language;
use palaclips_engine::events::Localized;

// Above the window, which waits for the answer.
#[cfg(not(test))]
pub fn pick_application(
    window: &slint::Window,
    language: Language,
    done: impl FnOnce(Option<PathBuf>) + 'static,
) -> Result<(), Localized> {
    use palaclips_app_core::i18n::text;
    use palaclips_app_core::internal_error;
    use slint::winit_030::WinitWindowAccessor;

    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(text(language, "dialog.pickApp"))
        .add_filter(text(language, "dialog.applications"), &["exe"]);
    if let Some(above) = window.with_winit_window(|parent| dialog.clone().set_parent(parent)) {
        dialog = above;
    }
    let asked = slint::spawn_local(async move {
        let picked = dialog.pick_file().await;
        done(picked.map(|file| file.path().to_owned()));
    });
    asked.map(|_| ()).map_err(|error| {
        tracing::warn!(%error, "sélecteur de fichier impossible à ouvrir");
        internal_error()
    })
}

#[cfg(test)]
thread_local! {
    pub static PICKED: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    pub static REFUSED: std::cell::RefCell<Option<Localized>> = const { std::cell::RefCell::new(None) };
}

// A test opens nothing on the desktop it runs on.
#[cfg(test)]
pub fn pick_application(
    _: &slint::Window,
    _: Language,
    done: impl FnOnce(Option<PathBuf>) + 'static,
) -> Result<(), Localized> {
    REFUSED.take().map_or(Ok(()), Err)?;
    done(PICKED.take());
    Ok(())
}

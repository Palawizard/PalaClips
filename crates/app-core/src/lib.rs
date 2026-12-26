pub mod actions;
mod app;
mod auto_arm;
pub mod checks;
pub mod clips;
mod closing;
pub mod compress;
mod explorer;
pub mod export;
pub mod hotkeys;
pub mod i18n;
pub mod joining;
pub mod left_aside;
pub mod library;
pub mod logging;
pub mod notice;
mod react;
mod rendering;
mod replacing;
pub mod settings;
mod shell;
pub mod status;
pub mod system;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod tray;
pub mod updates;
pub mod view;

pub use app::{AppCore, MAX_PREVIEWS};
pub use shell::{AppEvent, Shell, WindowWatch};

use palaclips_engine::events::Localized;

pub fn internal_error() -> Localized {
    Localized::new("internal_error")
}

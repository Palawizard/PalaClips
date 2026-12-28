#[cfg(windows)]
pub mod audio;
#[cfg(windows)]
mod awake;
pub mod calibrate;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod chime;
pub mod clock;
pub mod config;
#[cfg(windows)]
mod decode;
#[cfg(windows)]
pub mod diagnostic;
#[cfg(windows)]
pub mod encode;
#[cfg(windows)]
pub mod engine;
pub mod error;
pub mod events;
#[cfg(windows)]
pub mod foreground;
#[cfg(windows)]
pub mod games;
#[cfg(windows)]
pub mod library;
pub mod migrate;
#[cfg(windows)]
pub mod mux;
#[cfg(windows)]
mod packets;
#[cfg(windows)]
pub mod paths;
#[cfg(windows)]
pub mod perf;
#[cfg(windows)]
pub mod player;
#[cfg(windows)]
mod readable;
#[cfg(windows)]
pub mod record;
pub mod replay;
#[cfg(windows)]
pub mod sources;
#[cfg(windows)]
mod steam;
#[cfg(windows)]
pub mod taskbar;
#[cfg(test)]
mod test_log;

pub use config::EngineConfig;
pub use error::{EngineError, Result};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

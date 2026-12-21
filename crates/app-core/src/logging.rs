use std::path::Path;

use palaclips_engine::events::Localized;
use palaclips_engine::paths;
use tracing_appender::rolling::{RollingFileAppender, Rotation};

const LOG_FILES: usize = 7;
const LOG_FILTER: &str =
    "warn,palaclips=info,palaclips_engine=info,palaclips_app_core=info,palaclips_app_lib=info";

pub fn init() -> Result<(), Localized> {
    let dir = paths::log_dir()?;
    let appender = appender(&dir)?;
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| LOG_FILTER.into());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(appender)
        .try_init()
        .map_err(unavailable)?;
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(%info, "panique");
        default_hook(info);
    }));
    Ok(())
}

fn appender(dir: &Path) -> Result<RollingFileAppender, Localized> {
    RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("palaclips")
        .filename_suffix("log")
        .max_log_files(LOG_FILES)
        .build(dir)
        .map_err(|error| {
            let cause = std::error::Error::source(&error).map(ToString::to_string);
            unavailable(cause.unwrap_or_else(|| error.to_string()))
        })
}

fn unavailable(detail: impl std::fmt::Display) -> Localized {
    Localized::new("log_unavailable").with("detail", detail.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    #[test]
    fn a_log_folder_that_cannot_be_written_is_reported() {
        let scratch = Scratch::new("log-folder");
        assert!(appender(&scratch.join("logs")).is_ok());
        let file = scratch.join("file");
        std::fs::write(&file, b"").expect("write");
        let refused = appender(&file).expect_err("not a folder");
        assert_eq!(refused.code, "log_unavailable");
    }
}

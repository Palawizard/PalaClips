use std::path::Path;

use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Losses {
    pub late_start_secs: Option<f64>,
    pub missing_secs: Option<f64>,
    pub late_tracks: Vec<usize>,
}

impl Losses {
    pub(super) fn log(&self, source: &Path) {
        let source = source.display();
        if let Some(late_start_secs) = self.late_start_secs {
            tracing::warn!(
                %source,
                late_start_secs,
                "the file starts later than asked: no readable image before"
            );
        }
        if let Some(missing_secs) = self.missing_secs {
            tracing::warn!(
                %source,
                missing_secs,
                "the file is shorter than asked: the clip ends before the chosen end"
            );
        }
    }
}

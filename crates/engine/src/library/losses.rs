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
                "fichier commencé plus tard que demandé : aucune image lisible avant"
            );
        }
        if let Some(missing_secs) = self.missing_secs {
            tracing::warn!(
                %source,
                missing_secs,
                "fichier plus court que demandé : le clip s'arrête avant la fin choisie"
            );
        }
    }
}

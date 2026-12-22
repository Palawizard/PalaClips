use std::io;

use palaclips_engine::events::Localized;

#[derive(Debug, thiserror::Error)]
pub enum Problem {
    #[error("serveur des mises à jour injoignable : {0}")]
    Unreachable(#[from] ureq::Error),
    #[error("annonce de la version illisible : {0}")]
    Unreadable(String),
    #[error("installeur refusé : {0}")]
    Refused(String),
    #[error("installeur non enregistré : {0}")]
    NotWritten(io::Error),
    #[error("installeur non démarré : {0}")]
    NotStarted(io::Error),
    #[error("installeur terminé sans remplacer PalaClips, code {0:?}")]
    Stopped(Option<i32>),
}

impl Problem {
    pub fn localized(&self) -> Localized {
        let reason = match self {
            Self::Unreachable(_) => Localized::new("update_unreachable"),
            Self::Unreadable(_) => Localized::new("update_unreadable"),
            Self::Refused(_) => Localized::new("update_refused"),
            Self::NotWritten(_) => Localized::new("update_not_written"),
            Self::NotStarted(_) => Localized::new("update_not_started"),
            Self::Stopped(_) => Localized::new("update_stopped"),
        };
        Localized::new("update_failed").with("detail", reason)
    }
}

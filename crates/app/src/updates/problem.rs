use std::io;

use palaclips_engine::events::Localized;

#[derive(Debug, thiserror::Error)]
pub enum Problem {
    #[error("serveur des mises à jour injoignable : {0}")]
    Unreachable(ureq::Error),
    #[error("réponse inattendue du serveur des mises à jour : {0}")]
    Answered(ureq::Error),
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

impl From<ureq::Error> for Problem {
    fn from(error: ureq::Error) -> Self {
        use ureq::Error::{
            BodyExceedsLimit, LargeResponseHeader, Protocol, RedirectFailed, RequireHttpsOnly,
            StatusCode, TooManyRedirects,
        };
        match error {
            StatusCode(_)
            | BodyExceedsLimit(_)
            | LargeResponseHeader(..)
            | Protocol(_)
            | RedirectFailed
            | TooManyRedirects
            | RequireHttpsOnly(_) => Self::Answered(error),
            _ => Self::Unreachable(error),
        }
    }
}

impl Problem {
    pub fn localized(&self) -> Localized {
        let reason = match self {
            Self::Unreachable(_) => Localized::new("update_unreachable"),
            Self::Answered(_) => Localized::new("update_server_error"),
            Self::Unreadable(_) => Localized::new("update_unreadable"),
            Self::Refused(_) => Localized::new("update_refused"),
            Self::NotWritten(_) => Localized::new("update_not_written"),
            Self::NotStarted(_) => Localized::new("update_not_started"),
            Self::Stopped(_) => Localized::new("update_stopped"),
        };
        Localized::new("update_failed").with("detail", reason)
    }
}

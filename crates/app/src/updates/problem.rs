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
    #[error("installeur bloqué : {0}")]
    Blocked(io::Error),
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
    pub fn on_disk(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::NotWritten(error),
            _ => Self::Blocked(error),
        }
    }

    pub fn localized(&self) -> Localized {
        let reason = match self {
            Self::Unreachable(_) => Localized::new("update_unreachable"),
            Self::Answered(_) => Localized::new("update_server_error"),
            Self::Unreadable(_) => Localized::new("update_unreadable"),
            Self::Refused(_) => Localized::new("update_refused"),
            Self::NotWritten(_) => Localized::new("update_not_written"),
            Self::Blocked(_) => Localized::new("update_blocked"),
            Self::NotStarted(_) => Localized::new("update_not_started"),
            Self::Stopped(_) => Localized::new("update_stopped"),
        };
        Localized::new("update_failed").with("detail", reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_full_disk_is_told_as_a_lack_of_space() {
        const FULL_DISK: i32 = 112;
        const INFECTED_FILE: i32 = 225;
        for (code, reason) in [
            (FULL_DISK, "update_not_written"),
            (INFECTED_FILE, "update_blocked"),
        ] {
            let problem = Problem::on_disk(io::Error::from_raw_os_error(code));
            assert_eq!(problem.localized().params["detail"]["code"], reason);
        }
    }
}

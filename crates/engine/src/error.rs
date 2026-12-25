use std::path::PathBuf;

use thiserror::Error;

use crate::clock::Hns;
use crate::config::{NameProblem, VideoCodec};
use crate::events::Localized;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingTarget {
    PrimaryMonitor,
    Monitor(String),
    Window(String),
}

impl std::fmt::Display for MissingTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PrimaryMonitor => write!(f, "aucun écran principal"),
            Self::Monitor(name) => write!(f, "l'écran {name} n'est pas branché"),
            Self::Window(exe) => write!(f, "aucune fenêtre de {exe} n'est ouverte"),
        }
    }
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("réglage invalide : {0}")]
    InvalidConfig(String),

    #[error("nom refusé « {1} » : {0:?}")]
    InvalidName(NameProblem, String),

    #[error("un clip porte déjà le nom « {0} »")]
    ClipNameTaken(String),

    #[error("bibliothèque des clips : {0}")]
    Library(String),

    #[error(
        "aucun encodeur de la carte graphique n'a fonctionné : mets à jour le pilote de ta carte graphique, ou choisis « Processeur » dans Réglages > Replay & qualité"
    )]
    NoHardwareEncoder,

    #[error(
        "aucun encodeur vidéo n'a fonctionné, ni sur la carte graphique ni sur le processeur : mets à jour Windows et le pilote de ta carte graphique, puis relance PalaClips"
    )]
    NoVideoEncoder,

    #[error("PalaClips ne sait pas encoder en {} sur ce PC avec l'encodeur choisi : choisis un autre codec", .0.label())]
    CodecUnavailable(VideoCodec),

    #[error("la capture audio par application nécessite Windows 11 (build 20348 ou plus récent)")]
    UnsupportedWindowsBuild,

    #[error("cible de capture introuvable : {0}")]
    TargetNotFound(MissingTarget),

    #[error("la capture a échoué : {0}")]
    Capture(String),

    #[error(
        "sortie vidéo refusée : {} est limité à {limit} px de côté et la vidéo ferait {width}×{height} : choisis une résolution de sortie plus basse ou un autre codec",
        .codec.label()
    )]
    OutputTooLarge {
        codec: VideoCodec,
        limit: u32,
        width: u32,
        height: u32,
    },

    #[error(
        "sortie vidéo refusée : la carte graphique refuse d'encoder {width}×{height} à {fps} i/s en {} : choisis une résolution de sortie plus basse ou un autre codec",
        .codec.label()
    )]
    OutputUnsupported {
        codec: VideoCodec,
        width: u32,
        height: u32,
        fps: u32,
    },

    #[error("l'encodeur vidéo a échoué : {0}")]
    Encoder(String),

    #[error("écriture du fichier vidéo impossible : {0}")]
    Mux(String),

    #[error("la capture audio a échoué : {0}")]
    Audio(String),

    #[error("lecture du fichier vidéo impossible : {0}")]
    Read(String),

    #[error("fichier vidéo abîmé : {0}")]
    ClipDamaged(&'static str),

    #[error("affichage du clip arrêté : {0}")]
    PlaybackScreenLost(String),

    #[error("arrêt du fil {0} du lecteur")]
    PlaybackStopped(&'static str),

    #[error("la capture audio a échoué : la piste « {0} » s'est arrêtée")]
    TrackStopped(String),

    #[error("la source de capture n'est plus disponible : la fenêtre capturée a été fermée")]
    CapturedWindowClosed,

    #[error("la source de capture n'est plus disponible : la capture vidéo s'est arrêtée")]
    VideoCaptureStopped,

    #[error("l'encodeur vidéo s'est arrêté")]
    VideoEncoderStopped,

    #[error("le PC était en veille ou figé")]
    PcWasAsleep(Hns),

    #[error("erreur disque : {0}")]
    Io(#[from] std::io::Error),

    #[error("un calibrage est déjà en cours")]
    CalibrationBusy,

    #[error("un enregistrement est en cours")]
    RecordingRunning,

    #[error("dossier des clips inaccessible : {}", .0.display())]
    ClipsFolderUnreachable(PathBuf),

    #[error("clip en cours de copie ou illisible : {0}")]
    ClipBusy(String),

    #[error("clips impossibles à lire : {}", .0.display())]
    ClipsUnreadable(PathBuf),

    #[error("le disque des clips est plein")]
    DiskFull,

    #[error("la découpe doit durer au moins une demi-seconde")]
    ExportTooShort,

    #[error("aucune image à exporter dans cette partie du clip")]
    ExportEmpty,

    #[error("export annulé")]
    ExportCancelled,

    #[error("compression annulée")]
    CompressCancelled,

    #[error("ce fichier n'a pas de piste vidéo lisible")]
    NotAVideo,

    #[error("ce fichier n'existe plus : il a été supprimé ou déplacé")]
    FileMissing,

    #[error("Windows ne peut pas mettre ce fichier à la Corbeille")]
    NoRecycleBin,

    #[error("Windows n'a pas mis ce fichier à la Corbeille : {0}")]
    NotRecycled(String),

    #[error("l'original est remplacé, mais la mise à la Corbeille a signalé une erreur")]
    OriginalMaybeLost,

    #[error("l'original n'a pas repris sa place, il est gardé sous le nom {0}")]
    OriginalAside(String),

    #[error("rien n'a été copié, le presse-papiers ne répond pas : {0}")]
    Clipboard(String),

    #[error("cible trop petite pour cette durée : il faut au moins {min_mb} Mo")]
    TargetTooSmall { min_mb: u64 },

    #[error("le fichier compressé dépasse encore la cible après trois essais")]
    OverTarget,

    #[error("le calibrage s'est arrêté")]
    CalibrationStopped,

    #[error("le moteur PalaClips est arrêté")]
    Stopped,

    #[error("aucun replay à sauvegarder : le replay n'est pas armé")]
    ReplayNotArmed,

    #[error("aucun replay à sauvegarder : aucun flux")]
    NoStream,

    #[error("moins de {} s de plus en mémoire", min_clip_secs())]
    ClipTooShort,
}

fn min_clip_secs() -> i64 {
    crate::replay::MIN_CLIP.0 / crate::clock::HNS_PER_SECOND
}

impl EngineError {
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Capture(_)
                | Self::Encoder(_)
                | Self::Audio(_)
                | Self::TrackStopped(_)
                | Self::VideoCaptureStopped
                | Self::VideoEncoderStopped
                | Self::PcWasAsleep(_)
        )
    }

    pub fn localized(&self) -> Localized {
        match self {
            Self::InvalidConfig(detail) => Localized::new("invalid_config").with("detail", detail),
            Self::InvalidName(problem, name) => problem.localized(name),
            Self::ClipNameTaken(name) => Localized::new("clip_name_taken").with("name", name),
            Self::Library(detail) => Localized::new("library_failed").with("detail", detail),
            Self::NoHardwareEncoder => Localized::new("no_hardware_encoder"),
            Self::NoVideoEncoder => Localized::new("no_video_encoder"),
            Self::CodecUnavailable(codec) => {
                Localized::new("codec_unavailable").with("codec", codec.label())
            }
            Self::UnsupportedWindowsBuild => Localized::new("unsupported_windows_build"),
            Self::TargetNotFound(target) => target.localized(),
            Self::Capture(detail) => Localized::new("capture_failed").with("detail", detail),
            Self::OutputTooLarge {
                codec,
                limit,
                width,
                height,
            } => Localized::new("output_too_large")
                .with("codec", codec.label())
                .with("limit", limit)
                .with("width", width)
                .with("height", height),
            Self::OutputUnsupported {
                codec,
                width,
                height,
                fps,
            } => Localized::new("output_unsupported")
                .with("codec", codec.label())
                .with("width", width)
                .with("height", height)
                .with("fps", fps),
            Self::Encoder(detail) => Localized::new("encoder_failed").with("detail", detail),
            Self::Mux(detail) => Localized::new("mux_failed").with("detail", detail),
            Self::Audio(detail) => Localized::new("audio_failed").with("detail", detail),
            Self::Read(detail) => Localized::new("read_failed").with("detail", detail),
            Self::ClipDamaged(_) => Localized::new("clip_damaged"),
            Self::PlaybackScreenLost(detail) => {
                Localized::new("playback_screen_lost").with("detail", detail)
            }
            Self::PlaybackStopped(_) => Localized::new("playback_stopped"),
            Self::TrackStopped(track) => Localized::new("track_stopped").with("track", track),
            Self::CapturedWindowClosed => Localized::new("captured_window_closed"),
            Self::VideoCaptureStopped => Localized::new("video_capture_stopped"),
            Self::VideoEncoderStopped => Localized::new("video_encoder_stopped"),
            Self::PcWasAsleep(_) => Localized::new("pc_was_asleep"),
            Self::Io(error) => Localized::new("disk_error").with("detail", error.to_string()),
            Self::CalibrationBusy => Localized::new("calibration_busy"),
            Self::RecordingRunning => Localized::new("recording_running"),
            Self::ClipsFolderUnreachable(dir) => {
                Localized::new("clips_folder_unreachable").with("dir", dir.display().to_string())
            }
            Self::ClipBusy(name) => Localized::new("clip_busy").with("name", name),
            Self::ClipsUnreadable(path) => {
                Localized::new("clips_unreadable").with("path", path.display().to_string())
            }
            Self::DiskFull => Localized::new("disk_full"),
            Self::ExportTooShort => Localized::new("export_too_short"),
            Self::ExportEmpty => Localized::new("export_empty"),
            Self::ExportCancelled => Localized::new("export_cancelled"),
            Self::CompressCancelled => Localized::new("compress_cancelled"),
            Self::NotAVideo => Localized::new("not_a_video"),
            Self::FileMissing => Localized::new("file_missing"),
            Self::NoRecycleBin => Localized::new("replace_no_bin"),
            Self::NotRecycled(_) => Localized::new("not_recycled"),
            Self::OriginalMaybeLost => Localized::new("replace_maybe_lost"),
            Self::Clipboard(detail) => Localized::new("clipboard_failed").with("detail", detail),
            Self::OriginalAside(new) => Localized::new("replace_original_aside").with("name", new),
            Self::TargetTooSmall { min_mb } => {
                Localized::new("target_too_small").with("min_mb", *min_mb)
            }
            Self::OverTarget => Localized::new("over_target"),
            Self::CalibrationStopped => Localized::new("calibration_stopped"),
            Self::Stopped => Localized::new("engine_stopped"),
            Self::ReplayNotArmed => Localized::new("replay_not_armed"),
            Self::NoStream => Localized::new("no_stream"),
            Self::ClipTooShort => Localized::new("clip_too_short").with("seconds", min_clip_secs()),
        }
    }
}

impl NameProblem {
    fn localized(self, name: &str) -> Localized {
        match self {
            Self::Empty => Localized::new("name_empty"),
            Self::ForbiddenCharacters => {
                Localized::new("name_forbidden_characters").with("name", name)
            }
            Self::Reserved => Localized::new("name_reserved").with("name", name),
        }
    }
}

impl MissingTarget {
    fn localized(&self) -> Localized {
        match self {
            Self::PrimaryMonitor => Localized::new("primary_monitor_missing"),
            Self::Monitor(name) => Localized::new("monitor_missing").with("name", name),
            Self::Window(exe) => Localized::new("window_missing").with("exe", exe),
        }
    }
}

impl From<EngineError> for Localized {
    fn from(error: EngineError) -> Self {
        error.localized()
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_capture_and_encoding_failures_trigger_an_automatic_restart() {
        assert!(EngineError::Encoder("device removed".into()).is_transient());
        assert!(EngineError::Capture("lost".into()).is_transient());
        assert!(EngineError::VideoCaptureStopped.is_transient());
        assert!(EngineError::VideoEncoderStopped.is_transient());
        assert!(EngineError::TrackStopped("Micro".into()).is_transient());
        assert!(EngineError::PcWasAsleep(Hns::ZERO).is_transient());
        assert!(!EngineError::CapturedWindowClosed.is_transient());
        assert!(!EngineError::DiskFull.is_transient());
        assert!(!EngineError::NoHardwareEncoder.is_transient());
        assert!(!EngineError::NoVideoEncoder.is_transient());
    }

    #[test]
    fn a_refused_output_keeps_its_numbers_as_parameters() {
        let error = EngineError::OutputTooLarge {
            codec: VideoCodec::H264,
            limit: 4096,
            width: 5120,
            height: 1440,
        };
        let text = error.localized();
        assert_eq!(text.code, "output_too_large");
        assert_eq!(text.params["codec"], "H.264");
        assert_eq!(text.params["width"], 5120);
        assert!(error.to_string().contains("5120×1440"));
    }

    #[test]
    fn a_too_short_clip_names_the_minimum_duration() {
        let text = EngineError::ClipTooShort.localized();
        assert_eq!(text.code, "clip_too_short");
        assert_eq!(text.params["seconds"], 3);
    }
}

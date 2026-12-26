use std::path::PathBuf;

use thiserror::Error;

use crate::clock::Hns;
use crate::config::{NameProblem, VideoCodec};
use crate::events::Localized;
use crate::library::STOP_FREE_BYTES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingTarget {
    PrimaryMonitor,
    Monitor(String),
    Window(String),
}

impl std::fmt::Display for MissingTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PrimaryMonitor => write!(f, "no primary screen"),
            Self::Monitor(name) => write!(f, "screen {name} is not plugged in"),
            Self::Window(exe) => write!(f, "no window of {exe} is open"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinDifference {
    Codec,
    Size,
    Fps,
    Encoder,
    Tracks,
    Sound,
}

impl JoinDifference {
    fn localized(self, clip: &str, first: &str) -> Localized {
        let code = match self {
            Self::Codec => "join_codec_differs",
            Self::Size => "join_size_differs",
            Self::Fps => "join_fps_differs",
            Self::Encoder => "join_encoder_differs",
            Self::Tracks => "join_tracks_differ",
            Self::Sound => "join_sound_differs",
        };
        Localized::new(code).with("clip", clip).with("first", first)
    }
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("invalid setting: {0}")]
    InvalidConfig(String),

    #[error("name '{1}' refused: {0:?}")]
    InvalidName(NameProblem, String),

    #[error("a clip already has the name '{0}'")]
    ClipNameTaken(String),

    #[error("clip library: {0}")]
    Library(String),

    #[error(
        "no encoder of the graphics card worked: update the driver or choose another encoder in Settings > Hardware"
    )]
    NoHardwareEncoder,

    #[error(
        "the selected graphics card is unavailable: choose another encoder in Settings > Hardware"
    )]
    AdapterUnavailable,

    #[error(
        "no video encoder worked, neither on the graphics card nor on the processor: update Windows and the driver of your graphics card, then restart PalaClips"
    )]
    NoVideoEncoder,

    #[error("PalaClips can not encode in {} on this PC with the chosen encoder: choose another codec", .0.label())]
    CodecUnavailable(VideoCodec),

    #[error("audio capture per application needs Windows 11 (build 20348 or later)")]
    UnsupportedWindowsBuild,

    #[error("capture target not found: {0}")]
    TargetNotFound(MissingTarget),

    #[error("the capture failed: {0}")]
    Capture(String),

    #[error(
        "video output refused: {} is limited to {limit} px per side and the video would be {width}×{height}: choose a lower output resolution or another codec",
        .codec.label()
    )]
    OutputTooLarge {
        codec: VideoCodec,
        limit: u32,
        width: u32,
        height: u32,
    },

    #[error(
        "video output refused: the graphics card refuses to encode {width}×{height} at {fps} fps in {}: choose a lower output resolution or another codec",
        .codec.label()
    )]
    OutputUnsupported {
        codec: VideoCodec,
        width: u32,
        height: u32,
        fps: u32,
    },

    #[error("the video encoder failed: {0}")]
    Encoder(String),

    #[error("the video file could not be written: {0}")]
    Mux(String),

    #[error("the audio capture failed: {0}")]
    Audio(String),

    #[error("the video file could not be read: {0}")]
    Read(String),

    #[error("{clip}: {error}")]
    OfClip {
        clip: String,
        error: Box<EngineError>,
    },

    #[error("damaged video file: {0}")]
    ClipDamaged(&'static str),

    #[error("clip display stopped: {0}")]
    PlaybackScreenLost(String),

    #[error("the {0} thread of the player stopped")]
    PlaybackStopped(&'static str),

    #[error("the audio capture failed: track '{0}' stopped")]
    TrackStopped(String),

    #[error("the capture source is no longer available: the captured window was closed")]
    CapturedWindowClosed,
    #[error("a recording is running: stop it before disarming the replay")]
    DisarmWhileRecording,

    #[error("the capture source is no longer available: the video capture stopped")]
    VideoCaptureStopped,

    #[error("the video encoder stopped")]
    VideoEncoderStopped,

    #[error("the PC was asleep or frozen")]
    PcWasAsleep(Hns),

    #[error("disk error: {0}")]
    Io(#[from] std::io::Error),

    #[error("a calibration is already running")]
    CalibrationBusy,

    #[error("a recording is running")]
    RecordingRunning,

    #[error("clips folder can not be reached: {}", .0.display())]
    ClipsFolderUnreachable(PathBuf),

    #[error("clip being copied or not readable: {0}")]
    ClipBusy(String),

    #[error("clips can not be read: {}", .0.display())]
    ClipsUnreadable(PathBuf),

    #[error("the disk of the clips is full")]
    DiskFull,

    #[error("not enough room on {drive}: {missing_mb} MB more are needed")]
    NotEnoughSpace { drive: String, missing_mb: u64 },

    #[error("the cut must last at least half a second")]
    ExportTooShort,

    #[error("no image to export in this part of the clip")]
    ExportEmpty,

    #[error("clips can not be joined: '{clip}' differs from '{first}' ({difference:?})")]
    JoinRefused {
        difference: JoinDifference,
        clip: String,
        first: String,
    },

    #[error("export cancelled")]
    ExportCancelled,

    #[error("compression cancelled")]
    CompressCancelled,

    #[error("this file has no readable video track")]
    NotAVideo,

    #[error("this file no longer exists: it was deleted or moved")]
    FileMissing,

    #[error("Windows can not send this file to the recycle bin")]
    NoRecycleBin,

    #[error("Windows did not send this file to the recycle bin: {0}")]
    NotRecycled(String),

    #[error("the original is replaced, but the recycle bin reported an error")]
    OriginalMaybeLost,

    #[error("the original did not get its place back, it is kept as {0}")]
    OriginalAside(String),

    #[error("nothing was copied, the clipboard does not answer: {0}")]
    Clipboard(String),

    #[error("the files could not be dragged: {0}")]
    Drag(String),

    #[error("target too small for this duration: at least {min_mb} MB are needed")]
    TargetTooSmall { min_mb: u64 },

    #[error("the compressed file is still over the target after three tries")]
    OverTarget,

    #[error("the calibration stopped")]
    CalibrationStopped,

    #[error("the PalaClips engine is stopped")]
    Stopped,

    #[error("no replay to save: the replay is not armed")]
    ReplayNotArmed,

    #[error("no replay to save: no stream")]
    NoStream,

    #[error("less than {} s more in memory", min_clip_secs())]
    ClipTooShort,
}

fn min_clip_secs() -> i64 {
    crate::replay::MIN_CLIP.0 / crate::clock::HNS_PER_SECOND
}

fn refused_output(code: &'static str, codec: VideoCodec, width: u32, height: u32) -> Localized {
    Localized::new(code)
        .with("codec", codec.label())
        .with("width", width)
        .with("height", height)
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
                | Self::CapturedWindowClosed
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
            Self::AdapterUnavailable => Localized::new("adapter_unavailable"),
            Self::CodecUnavailable(codec) => codec_unavailable(*codec),
            Self::UnsupportedWindowsBuild => Localized::new("unsupported_windows_build"),
            Self::TargetNotFound(target) => target.localized(),
            Self::Capture(detail) => Localized::new("capture_failed").with("detail", detail),
            Self::OutputTooLarge {
                codec,
                limit,
                width,
                height,
            } => refused_output("output_too_large", *codec, *width, *height).with("limit", limit),
            Self::OutputUnsupported {
                codec,
                width,
                height,
                fps,
            } => refused_output("output_unsupported", *codec, *width, *height).with("fps", fps),
            Self::Encoder(detail) => Localized::new("encoder_failed").with("detail", detail),
            Self::Mux(detail) => Localized::new("mux_failed").with("detail", detail),
            Self::Audio(detail) => Localized::new("audio_failed").with("detail", detail),
            Self::Read(detail) => Localized::new("read_failed").with("detail", detail),
            Self::OfClip { clip, error } => of_clip(clip, error),
            Self::ClipDamaged(_) => Localized::new("clip_damaged"),
            Self::PlaybackScreenLost(detail) => {
                Localized::new("playback_screen_lost").with("detail", detail)
            }
            Self::PlaybackStopped(_) => Localized::new("playback_stopped"),
            Self::TrackStopped(track) => Localized::new("track_stopped").with("track", track),
            Self::CapturedWindowClosed => Localized::new("captured_window_closed"),
            Self::DisarmWhileRecording => Localized::new("disarm_while_recording"),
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
            Self::NotEnoughSpace { drive, missing_mb } => not_enough_space(drive, *missing_mb),
            Self::ExportTooShort => Localized::new("export_too_short"),
            Self::ExportEmpty => Localized::new("export_empty"),
            Self::JoinRefused {
                difference,
                clip,
                first,
            } => difference.localized(clip, first),
            Self::ExportCancelled => Localized::new("export_cancelled"),
            Self::CompressCancelled => Localized::new("compress_cancelled"),
            Self::NotAVideo => Localized::new("not_a_video"),
            Self::FileMissing => Localized::new("file_missing"),
            Self::NoRecycleBin => Localized::new("no_recycle_bin"),
            Self::NotRecycled(_) => Localized::new("not_recycled"),
            Self::OriginalMaybeLost => Localized::new("replace_maybe_lost"),
            Self::Clipboard(detail) => Localized::new("clipboard_failed").with("detail", detail),
            Self::Drag(detail) => Localized::new("drag_failed").with("detail", detail),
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

fn codec_unavailable(codec: VideoCodec) -> Localized {
    Localized::new("codec_unavailable").with("codec", codec.label())
}

fn of_clip(clip: &str, error: &EngineError) -> Localized {
    let failed = Localized::new("clip_failed").with("clip", clip);
    failed.with("reason", error.localized())
}

fn not_enough_space(drive: &str, missing_mb: u64) -> Localized {
    Localized::new("not_enough_space")
        .with("drive", drive)
        .with("missing_mb", missing_mb)
        .with("kept_mb", STOP_FREE_BYTES / 1_000_000)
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
        assert!(EngineError::CapturedWindowClosed.is_transient());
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

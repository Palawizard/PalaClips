use palaclips_engine::EngineConfig;
use palaclips_engine::config::{CaptureTarget, VideoSettings};
use palaclips_engine::engine::ReplayEstimate;
use palaclips_engine::events::{EngineEvent, EngineState, SourceMode, TrackState};
use palaclips_engine::library::ClipSummary;
use serde_json::Value;

use crate::actions::Action;
use crate::i18n::{Language, phrase, render, text};
use crate::status::{AppStatus, REPLAY_ARM_FAILED};
use crate::view::drafts::file_name;
use crate::view::format::{bytes, clock, dimensions, read_together};
use crate::view::gallery::{Calendar, title_of, track_names};
use crate::view::games::app_name;

const NO_BREAK_SPACE: &str = "\u{a0}";
const PATH_PARTS_SHOWN: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayPhase {
    Armed,
    Idle,
    Arming,
    Disarming,
    Error,
}

impl ReplayPhase {
    pub fn name_key(self) -> &'static str {
        match self {
            Self::Armed => "status.phase.armed",
            Self::Idle => "status.phase.idle",
            Self::Arming => "status.phase.arming",
            Self::Disarming => "status.phase.disarming",
            Self::Error => "status.phase.error",
        }
    }

    pub fn toggle_key(self) -> &'static str {
        match self {
            Self::Armed | Self::Disarming => "status.disarm",
            Self::Idle | Self::Arming | Self::Error => "status.arm",
        }
    }

    pub fn mark(self) -> ReplayMark {
        match self {
            Self::Armed => ReplayMark::Armed,
            Self::Idle | Self::Arming | Self::Disarming => ReplayMark::Disarmed,
            Self::Error => ReplayMark::Failed,
        }
    }

    pub fn busy(self) -> bool {
        matches!(self, Self::Arming | Self::Disarming)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayMark {
    Disarmed,
    Armed,
    Recording,
    Failed,
}

impl ReplayMark {
    pub fn of(status: &AppStatus) -> Self {
        match status.state {
            EngineState::Idle if status.replay_failed() => Self::Failed,
            EngineState::Idle => Self::Disarmed,
            EngineState::ReplayArmed => Self::Armed,
            EngineState::Recording => Self::Recording,
        }
    }

    // The word the rail has room for.
    pub fn short_key(self) -> &'static str {
        match self {
            Self::Disarmed => "nav.disarmed",
            Self::Armed => "nav.armed",
            Self::Recording => "nav.recording",
            Self::Failed => "nav.failed",
        }
    }

    pub fn name_key(self) -> &'static str {
        match self {
            Self::Disarmed => ReplayPhase::Idle.name_key(),
            Self::Armed => ReplayPhase::Armed.name_key(),
            Self::Recording => "tray.recording",
            Self::Failed => ReplayPhase::Error.name_key(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PendingActions {
    replay: Option<ReplayPhase>,
    recording: bool,
}

impl PendingActions {
    pub fn started(&mut self, action: Action) {
        match action {
            Action::Arm => self.replay = Some(ReplayPhase::Arming),
            Action::Disarm | Action::EndReplay => self.replay = Some(ReplayPhase::Disarming),
            Action::StartRecording | Action::StopRecording => self.recording = true,
            Action::Save | Action::FinishClip => {}
        }
    }

    pub fn refused(&mut self) {
        *self = Self::default();
    }

    pub fn apply(&mut self, event: &EngineEvent) {
        match event {
            EngineEvent::StateChanged { .. } => *self = Self::default(),
            EngineEvent::Alert { text, .. } => match text.code {
                REPLAY_ARM_FAILED => *self = Self::default(),
                "recording_failed" => self.recording = false,
                _ => {}
            },
            _ => {}
        }
    }

    pub fn phase(&self, status: &AppStatus) -> ReplayPhase {
        if let Some(phase) = self.replay {
            return phase;
        }
        if status.state != EngineState::Idle {
            return ReplayPhase::Armed;
        }
        if status.replay_failed() {
            ReplayPhase::Error
        } else {
            ReplayPhase::Idle
        }
    }

    pub fn recording_locked(&self) -> bool {
        self.recording || self.replay.is_some()
    }
}

pub fn recording_config(config: &EngineConfig) -> Option<EngineConfig> {
    config.records_separately().then(|| config.for_recording())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualitySummary {
    pub format: String,
    pub size: String,
    pub label: String,
}

impl QualitySummary {
    pub fn new(language: Language, estimate: &ReplayEstimate, video: &VideoSettings) -> Self {
        let resolution = phrase(
            language,
            "status.resolutionFps",
            &[
                ("height", estimate.height.to_string().into()),
                ("fps", video.fps.to_string().into()),
            ],
        );
        let format = phrase(
            language,
            "status.qualityFormat",
            &[
                ("resolution", resolution.into()),
                ("codec", video.codec.label().into()),
            ],
        );
        let size = bytes(language, estimate.file_bytes_per_minute, 0).replace(' ', NO_BREAK_SPACE);
        let size = phrase(language, "status.qualitySize", &[("size", size.into())]);
        let summary = phrase(
            language,
            "status.qualitySummary",
            &[
                ("format", format.as_str().into()),
                ("size", size.as_str().into()),
            ],
        );
        let label = phrase(
            language,
            "status.qualityLink",
            &[("summary", summary.into())],
        );
        Self {
            format,
            size,
            label,
        }
    }
}

pub fn save_key(clip_in_progress: bool) -> &'static str {
    if clip_in_progress {
        "status.extend"
    } else {
        "status.save"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintWord {
    pub text: String,
    pub key: bool,
}

pub fn empty_hint(language: Language, keys: Option<&str>) -> String {
    match keys {
        None => text(language, "clips.emptyNoKeys"),
        Some(keys) => phrase(language, "clips.emptyWithKeys", &[("keys", keys.into())]),
    }
}

// The shortcut has its own font, and the line may break between any two words.
pub fn words_around_keys(sentence: &str, keys: Option<&str>) -> Vec<HintWord> {
    let words = |part: &str| -> Vec<HintWord> {
        let plain = |word: &str| HintWord {
            text: word.to_owned(),
            key: false,
        };
        part.split(' ')
            .filter(|word| !word.is_empty())
            .map(plain)
            .collect()
    };
    match (keys, sentence.split_once("{keys}")) {
        (Some(keys), Some((before, after))) => {
            let shortcut = HintWord {
                text: keys.to_owned(),
                key: true,
            };
            [words(before), vec![shortcut], words(after)].concat()
        }
        _ => words(sentence),
    }
}

pub fn empty_hint_words(language: Language, keys: Option<&str>) -> Vec<HintWord> {
    let sentence = match keys {
        None => "clips.emptyNoKeys",
        Some(_) => "clips.emptyWithKeys",
    };
    words_around_keys(&text(language, sentence), keys)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackTone {
    Active,
    Faint,
    Warning,
}

pub fn track_tone(state: Option<TrackState>) -> TrackTone {
    match state {
        Some(TrackState::Capturing) => TrackTone::Active,
        Some(TrackState::Waiting) | None => TrackTone::Faint,
        Some(TrackState::Silent | TrackState::Unavailable) => TrackTone::Warning,
    }
}

pub fn source_name(language: Language, status: &AppStatus, config: &EngineConfig) -> String {
    let names = &config.storage.game_names;
    if let Some(capture) = &status.capture {
        let source = capture.source.clone();
        let exe = source.params.get("exe").and_then(Value::as_str);
        let name = exe.map(|exe| app_name(names, exe).to_owned());
        return match name {
            Some(name) => render(language, &source.with("exe", name)),
            None => render(language, &source),
        };
    }
    match &config.capture {
        CaptureTarget::PrimaryMonitor => text(language, "messages.source_primary_screen"),
        CaptureTarget::Monitor { device_name, .. } => device_name.clone(),
        CaptureTarget::Window { exe_name, .. } => app_name(names, exe_name).to_owned(),
    }
}

pub fn source_mode(language: Language, mode: SourceMode) -> String {
    let size = dimensions(mode.width, mode.height);
    let Some(hz) = mode.refresh_hz else {
        return size;
    };
    let hz = phrase(language, "units.hz", &[("value", hz.into())]);
    format!("{size} · {hz}")
}

pub fn fell_back(status: &AppStatus) -> bool {
    let source = status.capture.as_ref().map(|capture| capture.source.code);
    source == Some("source_window_fallback")
}

pub fn countdown(ends_at_ms: u64, now_ms: u64) -> String {
    clock(ends_at_ms.saturating_sub(now_ms).div_ceil(1000) as f64)
}

pub fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split('\\').filter(|part| !part.is_empty()).collect();
    if parts.len() <= PATH_PARTS_SHOWN {
        return path.to_owned();
    }
    let shown = [&[parts[0], "…"], &parts[parts.len() - 2..]].concat();
    let shown = shown.join("\\");
    if path.starts_with(r"\\") {
        format!(r"\\{shown}")
    } else {
        shown
    }
}

pub fn track_state_key(state: TrackState) -> &'static str {
    match state {
        TrackState::Capturing => "roster.states.capturing",
        TrackState::Waiting => "roster.states.waiting",
        TrackState::Silent => "roster.states.silent",
        TrackState::Unavailable => "roster.states.unavailable",
    }
}

pub fn clip_name(clip: &ClipSummary) -> &str {
    let file = file_name(&clip.path);
    let name = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    title_of(&clip.game, name)
}

pub fn clip_description(calendar: &Calendar, clip: &ClipSummary) -> String {
    let language = calendar.language;
    let name = clip_name(clip);
    read_together(
        language,
        &[
            name,
            if name == clip.game { "" } else { &clip.game },
            &calendar.day_and_time(clip.modified_ms),
            &clock(clip.duration_secs),
            &track_names(language, &clip.tracks),
        ],
    )
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::{RecordVideo, VideoCodec};
    use palaclips_engine::events::{Localized, Severity};

    use super::*;

    #[test]
    fn the_rail_says_one_word_for_each_state_and_recording_comes_first() {
        let mut status = AppStatus::default();
        let mut said = |event: EngineEvent| {
            status.apply(&event);
            let mark = ReplayMark::of(&status);
            let words = Language::ALL.map(|language| text(language, mark.short_key()));
            (mark, words)
        };
        let words = |fr: &str, en: &str, es: &str, zh: &str| [fr, en, es, zh].map(str::to_owned);
        let disarmed = words("Désarmé", "Disarmed", "Desactivada", "回放已关闭");
        assert_eq!(
            said(state(EngineState::Idle)),
            (ReplayMark::Disarmed, disarmed)
        );
        let broken = words("En erreur", "Error", "Error", "回放出错");
        assert_eq!(
            said(failed("replay_arm_failed")),
            (ReplayMark::Failed, broken)
        );
        let armed = words("Armé", "Armed", "Activada", "回放已开启");
        assert_eq!(
            said(state(EngineState::ReplayArmed)),
            (ReplayMark::Armed, armed)
        );
        let recording = words("Enregistre", "Recording", "Grabando", "正在录屏");
        assert_eq!(
            said(state(EngineState::Recording)),
            (ReplayMark::Recording, recording.clone())
        );
        assert_eq!(
            said(failed("replay_stopped")),
            (ReplayMark::Recording, recording)
        );
    }
    use crate::status::alert;
    use crate::testing::{SCREEN, capture_started};
    use crate::view::time::Zone;

    fn failed(code: &'static str) -> EngineEvent {
        alert(Severity::Error, Localized::new(code))
    }

    fn state(state: EngineState) -> EngineEvent {
        EngineEvent::StateChanged { state }
    }

    #[test]
    fn the_phase_follows_the_action_then_the_engine() {
        let mut status = AppStatus::default();
        let mut pending = PendingActions::default();
        assert_eq!(pending.phase(&status), ReplayPhase::Idle);
        pending.started(Action::Arm);
        assert_eq!(pending.phase(&status), ReplayPhase::Arming);
        assert!(pending.recording_locked());
        let armed = state(EngineState::ReplayArmed);
        status.apply(&armed);
        pending.apply(&armed);
        assert_eq!(pending.phase(&status), ReplayPhase::Armed);
        assert!(!pending.recording_locked());
    }

    #[test]
    fn a_replay_that_could_not_arm_is_shown_as_an_error() {
        let mut status = AppStatus::default();
        let mut pending = PendingActions::default();
        pending.started(Action::Arm);
        let event = failed("replay_arm_failed");
        status.apply(&event);
        pending.apply(&event);
        assert_eq!(pending.phase(&status), ReplayPhase::Error);
    }

    #[test]
    fn a_refused_action_gives_the_buttons_back() {
        let mut pending = PendingActions::default();
        pending.started(Action::StartRecording);
        assert!(pending.recording_locked());
        pending.refused();
        assert!(!pending.recording_locked());
        pending.started(Action::StartRecording);
        pending.apply(&failed("recording_failed"));
        assert!(!pending.recording_locked());
    }

    #[test]
    fn the_quality_is_summed_up_in_the_language() {
        let video = VideoSettings {
            fps: 60,
            codec: VideoCodec::Hevc,
            ..VideoSettings::default()
        };
        let estimate = ReplayEstimate {
            source_width: 2560,
            source_height: 1440,
            width: 2560,
            height: 1440,
            video_kbps: 0,
            audio_tracks: 1,
            bytes: 0,
            file_bytes_per_minute: 150 * 1024 * 1024,
        };
        for (language, size, label) in [
            (
                Language::Fr,
                "≈\u{a0}150\u{a0}Mo/min",
                "Replay et qualité : 1440p60 · HEVC · ≈\u{a0}150\u{a0}Mo/min",
            ),
            (
                Language::En,
                "≈\u{a0}150\u{a0}MB/min",
                "Replay & quality: 1440p60 · HEVC · ≈\u{a0}150\u{a0}MB/min",
            ),
        ] {
            let quality = QualitySummary::new(language, &estimate, &video);
            assert_eq!(quality.format, "1440p60 · HEVC ·");
            assert_eq!(quality.size, size);
            assert_eq!(quality.label, label);
        }
    }

    #[test]
    fn the_empty_list_names_the_shortcut_when_there_is_one() {
        for language in Language::ALL {
            for keys in [Some("Alt+F10"), None] {
                let words = empty_hint_words(language, keys);
                let shown: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
                assert_eq!(shown.join(" "), empty_hint(language, keys));
                let shortcut: Vec<&str> = words
                    .iter()
                    .filter(|word| word.key)
                    .map(|word| word.text.as_str())
                    .collect();
                assert_eq!(shortcut, keys.into_iter().collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn a_button_says_what_it_will_do() {
        for (phase, key) in [
            (ReplayPhase::Idle, "status.arm"),
            (ReplayPhase::Arming, "status.arm"),
            (ReplayPhase::Error, "status.arm"),
            (ReplayPhase::Armed, "status.disarm"),
            (ReplayPhase::Disarming, "status.disarm"),
        ] {
            assert_eq!(phase.toggle_key(), key, "{phase:?}");
        }
        assert_eq!(save_key(false), "status.save");
        assert_eq!(save_key(true), "status.extend");
    }

    #[test]
    fn a_track_stands_out_only_when_silent_or_unavailable() {
        for (state, tone) in [
            (None, TrackTone::Faint),
            (Some(TrackState::Capturing), TrackTone::Active),
            (Some(TrackState::Waiting), TrackTone::Faint),
            (Some(TrackState::Silent), TrackTone::Warning),
            (Some(TrackState::Unavailable), TrackTone::Warning),
        ] {
            assert_eq!(track_tone(state), tone, "{state:?}");
        }
    }

    #[test]
    fn the_recording_quality_is_shown_only_when_it_differs() {
        let mut config = EngineConfig::default();
        assert!(recording_config(&config).is_none());
        let video = &config.video;
        config.record.video = Some(RecordVideo {
            fps: video.fps / 2,
            resolution: video.resolution,
            codec: video.codec,
            quality: video.quality,
            bitrate_kbps: video.bitrate_kbps,
        });
        let recording = recording_config(&config).expect("another quality");
        assert_eq!(recording.video.fps, config.video.fps / 2);
    }

    #[test]
    fn the_source_is_the_chosen_one_until_the_capture_runs() {
        let mut status = AppStatus::default();
        let config = EngineConfig {
            capture: CaptureTarget::Window {
                exe_name: "game.exe".into(),
                title_hint: None,
            },
            ..EngineConfig::default()
        };
        let name =
            |status: &AppStatus, config: &EngineConfig| source_name(Language::Fr, status, config);
        assert_eq!(name(&status, &config), "game");
        let mut named = config.clone();
        let names = &mut named.storage.game_names;
        names.insert("game.exe".into(), "My game".into());
        assert_eq!(name(&status, &named), "My game");
        let mut started = capture_started(&[]);
        if let EngineEvent::CaptureStarted { source, .. } = &mut started {
            *source = Localized::new("source_window_fallback").with("exe", "Game.exe");
        }
        status.apply(&started);
        assert_eq!(name(&status, &named), "Écran de My game");
        status.apply(&capture_started(&[]));
        assert_eq!(name(&status, &config), "Écran principal");
        assert_eq!(source_mode(Language::Fr, SCREEN), "2560×1440 · 240 Hz");
        let unknown = SourceMode {
            refresh_hz: None,
            ..SCREEN
        };
        assert_eq!(source_mode(Language::Fr, unknown), "2560×1440");
    }

    #[test]
    fn the_countdown_ends_at_zero_and_never_shows_zero_too_early() {
        assert_eq!(countdown(10_000, 0), "00:10");
        assert_eq!(countdown(10_000, 9_999), "00:01");
        assert_eq!(countdown(10_000, 10_000), "00:00");
        assert_eq!(countdown(10_000, 12_000), "00:00");
    }

    #[test]
    fn a_long_path_keeps_its_drive_and_its_last_two_folders() {
        assert_eq!(short_path(r"D:\Clips"), r"D:\Clips");
        assert_eq!(
            short_path(r"C:\Users\Someone\Videos\PalaClips"),
            r"C:\…\Videos\PalaClips"
        );
        assert_eq!(
            short_path(r"\\nas\media\videos\clips"),
            r"\\nas\…\videos\clips"
        );
    }

    #[test]
    fn a_card_reads_out_the_name_the_day_the_length_and_the_tracks() {
        let mut clip = ClipSummary {
            path: r"C:\Clips\a.mp4".into(),
            game: String::new(),
            modified_ms: 0,
            size_bytes: 1,
            duration_secs: 62.0,
            tracks: vec!["Mix complet".into(), "Micro".into()],
            thumbnail: None,
        };
        let calendar = Calendar {
            language: Language::Fr,
            zone: Zone::system(),
            now_ms: 0,
        };
        let read = clip_description(&calendar, &clip);
        assert!(read.to_lowercase().starts_with("a, aujourd'hui"), "{read}");
        assert!(read.ends_with("01:02, 2 pistes : Mix complet, Micro"));
        clip.game = "Fortnite".into();
        assert!(clip_description(&calendar, &clip).starts_with("a, Fortnite, "));
        clip.path = r"C:\Clips\Fortnite\Fortnite_2026-12-19_14-05-09_replay.mp4".into();
        assert_eq!(clip_name(&clip), "Fortnite");
        let read = clip_description(&calendar, &clip);
        assert_eq!(read.matches("Fortnite").count(), 1, "{read}");
    }
}

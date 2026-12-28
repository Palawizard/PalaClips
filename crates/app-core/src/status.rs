use palaclips_engine::events::{
    CAPTURE_ALERTS, EngineEvent, EngineState, Localized, Severity, SourceMode, TrackDescriptor,
    TrackKind, TrackState,
};
use serde::Serialize;

use crate::actions::{CLIP_FAILED, CLIP_INCOMPLETE, CLIPS_FAILED};
use crate::i18n::{self, Language};

pub(crate) const REPLAY_ARM_FAILED: &str = "replay_arm_failed";
pub(crate) const REPLAY_NOT_DISARMED: &str = "replay_not_disarmed";
const REPLAY_STOPPED: &str = "replay_stopped";
pub const REPLAY_FAILURES: [&str; 2] = [REPLAY_ARM_FAILED, REPLAY_STOPPED];
pub const CLIP_NOT_LISTED: &str = "clip_not_listed";
pub(crate) const HOTKEY_UNAVAILABLE: &str = "hotkey_unavailable";
pub const HOTKEYS_TAKEN: &str = "hotkeys_taken";

#[derive(Debug, Clone, Serialize)]
pub struct ActiveAlert {
    pub severity: Severity,
    #[serde(flatten)]
    pub text: Localized,
    pub message: String,
    // Tells an alert apart from the same one raised again.
    #[serde(skip)]
    pub raised: u64,
}

const ABOUT_A_CLIP: [&str; 3] = [CLIP_FAILED, CLIPS_FAILED, CLIP_INCOMPLETE];

impl ActiveAlert {
    // One alert for each code, but for clips: each one says its own failure.
    pub fn key(&self) -> String {
        if ABOUT_A_CLIP.contains(&self.text.code) {
            format!("{}:{}", self.text.code, self.message)
        } else {
            self.text.code.to_owned()
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureInfo {
    pub source: Localized,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub source_mode: SourceMode,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackInfo {
    pub title: String,
    pub kind: TrackKind,
    pub state: Option<TrackState>,
    pub source: Option<String>,
}

impl TrackInfo {
    pub fn named(descriptor: TrackDescriptor) -> Self {
        Self {
            title: descriptor.title,
            kind: descriptor.kind,
            state: None,
            source: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AppStatus {
    pub state: EngineState,
    pub buffered_secs: f64,
    pub buffer_bytes: u64,
    pub recording_secs: f64,
    pub recording_bytes: u64,
    pub clip_ends_at_ms: Option<u64>,
    pub capture: Option<CaptureInfo>,
    pub tracks: Vec<TrackInfo>,
    pub alerts: Vec<ActiveAlert>,
    #[serde(skip)]
    pub raised: u64,
}

impl AppStatus {
    // A clip that was asked for is still taking what comes after the press.
    pub fn has_a_clip_running(&self) -> bool {
        self.clip_ends_at_ms.is_some()
    }

    pub fn replay_failed(&self) -> bool {
        let failed = |alert: &ActiveAlert| REPLAY_FAILURES.contains(&alert.text.code);
        self.state == EngineState::Idle && self.alerts.iter().any(failed)
    }

    #[expect(clippy::too_many_lines)]
    pub fn apply(&mut self, event: &EngineEvent) {
        match event {
            EngineEvent::StateChanged { state } => {
                self.state = *state;
                if *state != EngineState::Recording {
                    self.recording_secs = 0.0;
                    self.recording_bytes = 0;
                    self.alerts
                        .retain(|alert| alert.text.code != REPLAY_NOT_DISARMED);
                }
                if *state != EngineState::Idle {
                    self.alerts
                        .retain(|alert| !REPLAY_FAILURES.contains(&alert.text.code));
                }
                if *state == EngineState::Idle {
                    self.clear_capture_alerts();
                    self.buffered_secs = 0.0;
                    self.buffer_bytes = 0;
                    self.capture = None;
                    for track in &mut self.tracks {
                        track.state = None;
                        track.source = None;
                    }
                }
            }
            EngineEvent::CaptureStarted {
                source,
                width,
                height,
                fps,
                source_mode,
                tracks,
                ..
            } => {
                self.clear_capture_alerts();
                self.buffered_secs = 0.0;
                self.buffer_bytes = 0;
                self.capture = Some(CaptureInfo {
                    source: source.clone(),
                    width: *width,
                    height: *height,
                    fps: *fps,
                    source_mode: *source_mode,
                });
                self.tracks = tracks.iter().cloned().map(TrackInfo::named).collect();
            }
            EngineEvent::SourceChanged { source_mode } => {
                if let Some(capture) = &mut self.capture {
                    capture.source_mode = *source_mode;
                }
            }
            EngineEvent::TracksRenamed { tracks } => {
                for (track, renamed) in self.tracks.iter_mut().zip(tracks) {
                    track.title = renamed.title.clone();
                }
            }
            EngineEvent::TrackChanged {
                track,
                state,
                source,
                ..
            } => {
                if let Some(track) = self.tracks.get_mut(*track) {
                    track.state = Some(*state);
                    track.source = source.clone();
                }
            }
            EngineEvent::ReplayStats {
                buffered_secs,
                bytes,
            } => {
                self.buffered_secs = *buffered_secs;
                self.buffer_bytes = *bytes;
            }
            EngineEvent::RecordingStats {
                elapsed_secs,
                bytes,
            } => {
                self.recording_secs = *elapsed_secs;
                self.recording_bytes = *bytes;
            }
            EngineEvent::ClipSaved { .. } => {
                self.alerts
                    .retain(|alert| alert.text.code != "clip_too_short");
            }
            EngineEvent::PostRoll { ends_in_secs } => {
                self.clip_ends_at_ms = ends_in_secs
                    .map(|seconds| unix_millis().saturating_add((seconds * 1000.0).round() as u64));
            }
            EngineEvent::Alert {
                severity,
                text,
                message,
            } => {
                let about_a_clip = ABOUT_A_CLIP.contains(&text.code);
                self.alerts.retain(|alert| {
                    alert.text.code != text.code || (about_a_clip && alert.text != *text)
                });
                self.raised += 1;
                self.alerts.push(ActiveAlert {
                    raised: self.raised,
                    severity: *severity,
                    text: text.clone(),
                    message: message.clone(),
                });
            }
            EngineEvent::AlertCleared { code } => {
                self.alerts.retain(|alert| alert.text.code != *code);
            }
            _ => {}
        }
    }

    fn clear_capture_alerts(&mut self) {
        self.alerts
            .retain(|alert| !CAPTURE_ALERTS.contains(&alert.text.code));
    }
}

pub fn unix_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

pub fn alert(severity: Severity, text: Localized) -> EngineEvent {
    EngineEvent::Alert {
        severity,
        message: i18n::render(Language::En, &text),
        text,
    }
}

pub(crate) fn hotkey_unavailable(keys: &str) -> EngineEvent {
    alert(
        Severity::Warning,
        Localized::new(HOTKEY_UNAVAILABLE).with("keys", keys),
    )
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::{ALERT_REPLAY_CPU, ALERT_REPLAY_FOLDER, SaveOrigin};

    use super::*;
    use crate::testing::{SCREEN, capture_started};

    #[test]
    fn status_follows_replay_stats_and_clears_when_disarmed() {
        let mut status = AppStatus::default();
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        });
        status.apply(&EngineEvent::ReplayStats {
            buffered_secs: 12.5,
            bytes: 64_000_000,
        });
        assert_eq!(status.state, EngineState::ReplayArmed);
        assert_eq!(status.buffer_bytes, 64_000_000);
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::Idle,
        });
        assert_eq!(status.buffered_secs, 0.0);
        assert_eq!(status.buffer_bytes, 0);
    }

    #[test]
    fn a_capture_that_starts_again_has_an_empty_buffer() {
        let mut status = AppStatus::default();
        status.apply(&EngineEvent::ReplayStats {
            buffered_secs: 12.5,
            bytes: 64_000_000,
        });
        status.apply(&capture_started(&[]));
        assert_eq!((status.buffered_secs, status.buffer_bytes), (0.0, 0));
    }

    #[test]
    fn track_states_follow_the_capture_and_reset_when_disarmed() {
        let mut status = AppStatus::default();
        status.apply(&capture_started(&[
            ("Mix complet", TrackKind::Mix),
            ("Discord", TrackKind::Application),
        ]));
        status.apply(&EngineEvent::TrackChanged {
            track: 1,
            title: "Discord".into(),
            state: TrackState::Waiting,
            source: None,
        });
        assert_eq!(status.tracks[1].state, Some(TrackState::Waiting));
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::Idle,
        });
        assert!(status.capture.is_none());
        assert_eq!(status.tracks.len(), 2);
        assert_eq!(status.tracks[1].state, None);
    }

    #[test]
    fn tracks_with_the_same_title_keep_separate_states() {
        let mut status = AppStatus::default();
        status.apply(&capture_started(&[
            ("Jeu", TrackKind::Game),
            ("Jeu", TrackKind::Game),
        ]));
        status.apply(&EngineEvent::TrackChanged {
            track: 1,
            title: "Jeu".into(),
            state: TrackState::Capturing,
            source: Some("game.exe".into()),
        });
        assert_eq!(status.tracks[0].state, None);
        assert_eq!(status.tracks[1].state, Some(TrackState::Capturing));
    }

    #[test]
    fn an_alert_of_the_start_lasts_until_the_next_capture() {
        for next in [
            capture_started(&[]),
            EngineEvent::StateChanged {
                state: EngineState::Idle,
            },
        ] {
            for code in [ALERT_REPLAY_FOLDER, ALERT_REPLAY_CPU] {
                let mut status = AppStatus::default();
                status.apply(&capture_started(&[]));
                status.apply(&alert(Severity::Warning, Localized::new(code)));
                assert_eq!(status.alerts.len(), 1);
                status.apply(&next);
                assert!(status.alerts.is_empty(), "{code} after {next:?}");
            }
        }
    }

    #[test]
    fn rearming_clears_the_previous_replay_failure() {
        let mut status = AppStatus::default();
        status.apply(&EngineEvent::Alert {
            severity: Severity::Error,
            text: Localized::new("replay_stopped"),
            message: "Le replay s'est arrêté.".into(),
        });
        status.apply(&hotkey_unavailable("Alt+F10"));
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        });
        assert_eq!(status.alerts.len(), 1);
        assert_eq!(status.alerts[0].text.code, "hotkey_unavailable");
    }

    fn rate_limited_alert() -> EngineEvent {
        EngineEvent::Alert {
            severity: Severity::Warning,
            text: Localized::new("capture_source_rate_limited")
                .with("rate", 165)
                .with("fps", 240),
            message: "Windows ne compose ton écran qu'à 165 Hz.".into(),
        }
    }

    #[test]
    fn a_restarted_capture_withdraws_the_rate_alert_of_the_previous_one() {
        let mut status = AppStatus::default();
        status.apply(&rate_limited_alert());
        status.apply(&hotkey_unavailable("Alt+F10"));
        status.apply(&capture_started(&[]));
        assert_eq!(status.alerts.len(), 1);
        assert_eq!(status.alerts[0].text.code, "hotkey_unavailable");
    }

    #[test]
    fn a_replay_that_stops_is_no_longer_said_to_go_on() {
        let mut status = AppStatus::default();
        status.apply(&alert(
            Severity::Warning,
            Localized::new("replay_restarted"),
        ));
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        });
        assert_eq!(status.alerts.len(), 1);
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::Idle,
        });
        assert!(status.alerts.is_empty());
    }

    #[test]
    fn the_source_follows_the_screen_or_window_while_capturing() {
        let mut status = AppStatus::default();
        let resized = SourceMode {
            width: 1280,
            height: 720,
            refresh_hz: None,
        };
        status.apply(&EngineEvent::SourceChanged {
            source_mode: resized,
        });
        assert!(status.capture.is_none());
        status.apply(&capture_started(&[]));
        status.apply(&EngineEvent::SourceChanged {
            source_mode: resized,
        });
        let capture = status.capture.expect("capture");
        assert_eq!(capture.source_mode, resized);
        assert_eq!(
            (capture.width, capture.height, capture.fps),
            (SCREEN.width, SCREEN.height, 60)
        );
    }

    #[test]
    fn a_cleared_alert_leaves_the_list() {
        let mut status = AppStatus::default();
        status.apply(&rate_limited_alert());
        status.apply(&EngineEvent::AlertCleared {
            code: "capture_source_rate_limited",
        });
        assert!(status.alerts.is_empty());
    }

    #[test]
    fn a_saved_clip_clears_the_too_short_notice() {
        let mut status = AppStatus::default();
        status.apply(&EngineEvent::Alert {
            severity: Severity::Info,
            text: Localized::new("clip_too_short"),
            message: "Rien de nouveau à sauvegarder.".into(),
        });
        status.apply(&EngineEvent::ClipSaved {
            path: "clip.mp4".into(),
            duration_secs: 12.0,
            save_latency_ms: 20,
            thumbnail: None,
            origin: SaveOrigin::Replay,
        });
        assert!(status.alerts.is_empty());
    }

    #[test]
    fn an_alert_code_is_listed_once_with_its_latest_message() {
        let mut status = AppStatus::default();
        status.apply(&hotkey_unavailable("Alt+F10"));
        status.apply(&hotkey_unavailable("Alt+F9"));
        assert_eq!(status.alerts.len(), 1);
        assert_eq!(status.alerts[0].text.params["keys"], "Alt+F9");
        assert!(status.alerts[0].message.contains(": Alt+F9."));
    }

    #[test]
    fn recording_stats_reset_when_the_recording_stops() {
        let mut status = AppStatus::default();
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::Recording,
        });
        status.apply(&EngineEvent::RecordingStats {
            elapsed_secs: 42.0,
            bytes: 9_000_000,
        });
        assert_eq!(status.recording_bytes, 9_000_000);
        status.apply(&EngineEvent::StateChanged {
            state: EngineState::ReplayArmed,
        });
        assert_eq!(status.recording_secs, 0.0);
        assert_eq!(status.recording_bytes, 0);
    }

    #[test]
    fn a_refusal_to_disarm_is_forgotten_with_the_recording_that_caused_it() {
        let mut status = AppStatus::default();
        let went_to = |state| EngineEvent::StateChanged { state };
        status.apply(&went_to(EngineState::Recording));
        let refused = Localized::new(REPLAY_NOT_DISARMED);
        status.apply(&alert(Severity::Warning, refused));
        assert_eq!(status.alerts.len(), 1);
        status.apply(&went_to(EngineState::ReplayArmed));
        assert!(status.alerts.is_empty(), "{:?}", status.alerts);
    }

    #[test]
    fn an_alert_reaches_the_front_as_a_code_with_parameters() {
        let json = serde_json::to_value(hotkey_unavailable("Alt+F10")).expect("json");
        assert_eq!(json["type"], "alert");
        assert_eq!(json["code"], "hotkey_unavailable");
        assert_eq!(json["params"]["keys"], "Alt+F10");
        assert!(
            json["message"]
                .as_str()
                .is_some_and(|text| text.contains("Alt+F10"))
        );
    }
}

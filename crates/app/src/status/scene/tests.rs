use palaclips_app_core::status::alert;
use palaclips_app_core::testing::capture_started;
use palaclips_engine::config::AppTrack;
use palaclips_engine::events::{CapturePerformance, EngineEvent, Localized, TrackKind, TrackState};
use slint::{Model, ModelRc};

use super::*;
use crate::ui::{ReplayMark as Mark, TrackTone};

fn scene<'a>(
    language: Language,
    phase: ReplayPhase,
    status: &'a AppStatus,
    config: &'a EngineConfig,
) -> Scene<'a> {
    Scene {
        language,
        status,
        config,
        phase,
    }
}

fn after(events: &[EngineEvent]) -> AppStatus {
    let mut status = AppStatus::default();
    for event in events {
        status.apply(event);
    }
    status
}

fn app_track(label: &str, enabled: bool) -> AppTrack {
    AppTrack {
        exe_name: format!("{label}.exe"),
        label: label.into(),
        enabled,
        sync_offset_ms: 0,
    }
}

#[test]
fn the_replay_cell_follows_the_phase() {
    let (status, config) = (AppStatus::default(), EngineConfig::default());
    for (phase, mark, armed, busy, toggle) in [
        (ReplayPhase::Armed, Mark::Armed, true, false, "Désarmer"),
        (ReplayPhase::Idle, Mark::Disarmed, false, false, "Armer"),
        (ReplayPhase::Arming, Mark::Disarmed, false, true, "Armer"),
        (
            ReplayPhase::Disarming,
            Mark::Disarmed,
            false,
            true,
            "Désarmer",
        ),
        (ReplayPhase::Error, Mark::Failed, false, false, "Armer"),
    ] {
        let cell = scene(Language::Fr, phase, &status, &config).replay(None, 0);
        assert_eq!(
            (cell.mark, cell.armed, cell.busy, cell.toggle.as_str()),
            (mark, armed, busy, toggle),
            "{phase:?}"
        );
    }
}

#[test]
fn the_replay_can_not_be_disarmed_while_it_records() {
    let config = EngineConfig::default();
    for (state, refused) in [
        (EngineState::Idle, ""),
        (EngineState::ReplayArmed, ""),
        (
            EngineState::Recording,
            "Un enregistrement est en cours : arrête-le avant de désarmer le replay.",
        ),
    ] {
        let status = after(&[EngineEvent::StateChanged { state }]);
        let cell = scene(Language::Fr, ReplayPhase::Armed, &status, &config).replay(None, 0);
        assert_eq!(cell.toggle_refused, refused);
    }
}

#[test]
fn the_buffer_shown_never_exceeds_the_replay_length() {
    let mut config = EngineConfig::default();
    config.replay.duration_secs = 90;
    for (buffered_secs, shown) in [(12.0, "00:12"), (95.0, "01:30")] {
        let status = after(&[EngineEvent::ReplayStats {
            buffered_secs,
            bytes: 1,
        }]);
        let cell = scene(Language::Fr, ReplayPhase::Armed, &status, &config).replay(None, 0);
        assert_eq!(
            (cell.buffered.as_str(), cell.total.as_str()),
            (shown, "01:30")
        );
    }
}

#[test]
fn a_clip_in_progress_offers_to_extend_it() {
    let config = EngineConfig::default();
    for (ends_at, countdown, save) in [(None, "", "Save"), (Some(11_500), "00:02", "Extend")] {
        let status = AppStatus {
            clip_ends_at_ms: ends_at,
            ..Default::default()
        };
        let cell = scene(Language::En, ReplayPhase::Armed, &status, &config).replay(None, 10_000);
        assert_eq!(
            (cell.countdown.as_str(), cell.save.as_str()),
            (countdown, save)
        );
    }
}

#[test]
fn the_recording_button_is_locked_while_an_action_runs() {
    let config = EngineConfig::default();
    let status = after(&[EngineEvent::StateChanged {
        state: EngineState::Recording,
    }]);
    for (phase, pending, locked) in [
        (ReplayPhase::Armed, false, false),
        (ReplayPhase::Armed, true, true),
        (ReplayPhase::Arming, false, true),
    ] {
        let cell = scene(Language::Fr, phase, &status, &config).recording(None, pending);
        assert!(cell.running);
        assert_eq!(cell.locked, locked, "{phase:?}");
    }
}

#[test]
fn a_track_stands_out_only_when_silent_or_unavailable() {
    let config = EngineConfig::default();
    for (state, tone) in [
        (TrackState::Capturing, TrackTone::Active),
        (TrackState::Waiting, TrackTone::Faint),
        (TrackState::Silent, TrackTone::Warning),
        (TrackState::Unavailable, TrackTone::Warning),
    ] {
        let status = after(&[
            capture_started(&[("Micro", TrackKind::Microphone)]),
            EngineEvent::TrackChanged {
                track: 0,
                title: "Micro".into(),
                state,
                source: Some("Micro USB".into()),
            },
        ]);
        let rows = scene(Language::Fr, ReplayPhase::Armed, &status, &config).tracks();
        assert_eq!(rows[0].tone, tone, "{state:?}");
        assert_eq!(
            (rows[0].number.as_str(), rows[0].source.as_str()),
            ("01", "Micro USB")
        );
    }
    let status = after(&[capture_started(&[("Micro", TrackKind::Microphone)])]);
    let rows = scene(Language::Fr, ReplayPhase::Armed, &status, &config).tracks();
    assert_eq!(
        (rows[0].state.as_str(), rows[0].tone),
        (UNKNOWN, TrackTone::Faint)
    );
}

#[test]
fn a_disabled_app_track_takes_no_color() {
    let mut config = EngineConfig::default();
    config.audio.app_tracks = vec![
        app_track("Discord", true),
        app_track("Spotify", false),
        app_track("Firefox", true),
    ];
    let status = after(&[capture_started(&[
        ("Mix", TrackKind::Mix),
        ("Micro", TrackKind::Microphone),
        ("Jeu", TrackKind::Game),
        ("Discord", TrackKind::Application),
        ("Firefox", TrackKind::Application),
    ])]);
    let rows = scene(Language::Fr, ReplayPhase::Armed, &status, &config).tracks();
    let colors: Vec<i32> = rows.iter().map(|row| row.color).collect();
    assert_eq!(colors, [0, 1, 2, 3, 4]);
}

#[test]
fn an_alert_offers_its_page_only_when_one_fixes_it() {
    let status = after(&[
        alert(
            Severity::Warning,
            Localized::new("hotkey_unavailable").with("keys", "Alt+F10"),
        ),
        alert(
            Severity::Warning,
            Localized::new("library_failed").with("detail", "accès refusé"),
        ),
    ]);
    let config = EngineConfig::default();
    let visible: Vec<&ActiveAlert> = status.alerts.iter().collect();
    let rows = scene(Language::Fr, ReplayPhase::Idle, &status, &config).alerts(&visible);
    let shown: Vec<_> = rows
        .iter()
        .map(|row| (row.gravity, row.fix.is_empty()))
        .collect();
    assert_eq!(shown, [(Gravity::Warning, false), (Gravity::Warning, true)]);
    assert_eq!(rows[1].text, "Bibliothèque des clips : accès refusé.");
    assert!(!rows[0].text.is_empty());
}

#[test]
fn a_cell_without_an_estimate_shows_no_quality() {
    let (status, config) = (AppStatus::default(), EngineConfig::default());
    let scene = scene(Language::Fr, ReplayPhase::Idle, &status, &config);
    let quality = QualitySummary {
        format: "1440p60 · H.264 ·".into(),
        size: "150 Mo/min".into(),
        label: "Replay".into(),
    };
    let shown = scene.replay(Some(quality), 0).quality;
    assert_eq!(
        [shown.format, shown.size, shown.label],
        ["1440p60 · H.264 ·", "150 Mo/min", "Replay"]
    );
    assert_eq!(scene.recording(None, false).quality, Quality::default());
}

#[test]
fn the_performance_cells_stay_empty_without_a_capture() {
    let (status, config) = (AppStatus::default(), EngineConfig::default());
    let scene = scene(Language::Fr, ReplayPhase::Idle, &status, &config);
    let cells = scene.performance(None);
    assert!(!cells.measured && !cells.capturing);
    let mut measures = Measures::read(&EngineEvent::PerformanceStats {
        cpu_percent: Some(1.0),
        cpu_max_percent: Some(2.0),
        engine_bytes: Some(1024),
        buffer_bytes: 1024,
        buffered_secs: 12.0,
        capture: None,
    })
    .expect("measures");
    let cells = scene.performance(Some(&measures));
    assert!(cells.measured && !cells.capturing);
    assert_eq!(cells.late, "");
    measures.capture = Some(CapturePerformance {
        encoder: "h264_nvenc".into(),
        width: 2560,
        height: 1440,
        fps: 60,
        repeated_percent: 1.0,
        late_total: 7,
        late_last_minute: 2,
        lag_max_ms: 3.0,
    });
    let cells = scene.performance(Some(&measures));
    assert!(cells.capturing);
    assert_eq!(cells.late, "7");
}

#[test]
fn a_card_is_the_same_only_with_the_same_tracks() {
    let card = |name: &str, tracks: &[i32]| ClipCard {
        name: name.into(),
        tracks: ModelRc::from(tracks),
        ..Default::default()
    };
    let shown = card("Jeu", &[0, 1]);
    assert!(same_card(&shown, &card("Jeu", &[0, 1])));
    assert!(!same_card(&shown, &card("Jeu", &[0, 2])));
    assert!(!same_card(&shown, &card("Autre", &[0, 1])));
    assert_eq!(shown.tracks.row_count(), 2);
}

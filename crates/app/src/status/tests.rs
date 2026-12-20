use palaclips_app_core::status::alert;
use palaclips_engine::config::AppTrack;
use palaclips_engine::events::{
    CapturePerformance, EngineEvent, Localized, SourceMode, TrackDescriptor,
};
use slint::Model;

use super::*;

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

fn capture(tracks: &[(&str, TrackKind)]) -> EngineEvent {
    EngineEvent::CaptureStarted {
        source: Localized::new("source_primary_screen"),
        width: 2560,
        height: 1440,
        fps: 60,
        source_mode: SourceMode {
            width: 2560,
            height: 1440,
            refresh_hz: Some(240),
        },
        tracks: tracks
            .iter()
            .map(|(title, kind)| TrackDescriptor {
                title: (*title).into(),
                kind: *kind,
            })
            .collect(),
    }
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
    for (phase, witness, armed, busy, toggle) in [
        (ReplayPhase::Armed, Witness::Armed, true, false, "Désarmer"),
        (ReplayPhase::Idle, Witness::Idle, false, false, "Armer"),
        (ReplayPhase::Arming, Witness::Idle, false, true, "Armer"),
        (
            ReplayPhase::Disarming,
            Witness::Idle,
            false,
            true,
            "Désarmer",
        ),
        (ReplayPhase::Error, Witness::Failed, false, false, "Armer"),
    ] {
        let cell = scene(Language::Fr, phase, &status, &config).replay(None, 0);
        assert_eq!(
            (cell.witness, cell.armed, cell.busy, cell.toggle.as_str()),
            (witness, armed, busy, toggle),
            "{phase:?}"
        );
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
fn a_track_warns_only_when_silent_or_unavailable() {
    let config = EngineConfig::default();
    for (state, warns) in [
        (TrackState::Capturing, false),
        (TrackState::Waiting, false),
        (TrackState::Silent, true),
        (TrackState::Unavailable, true),
    ] {
        let status = after(&[
            capture(&[("Micro", TrackKind::Microphone)]),
            EngineEvent::TrackChanged {
                track: 0,
                title: "Micro".into(),
                state,
                source: Some("Micro USB".into()),
            },
        ]);
        let rows = scene(Language::Fr, ReplayPhase::Armed, &status, &config).tracks();
        assert_eq!(rows[0].warns, warns, "{state:?}");
        assert_eq!(
            (rows[0].number.as_str(), rows[0].source.as_str()),
            ("01", "Micro USB")
        );
    }
    let status = after(&[capture(&[("Micro", TrackKind::Microphone)])]);
    let rows = scene(Language::Fr, ReplayPhase::Armed, &status, &config).tracks();
    assert_eq!((rows[0].state.as_str(), rows[0].warns), (UNKNOWN, false));
}

#[test]
fn a_disabled_app_track_takes_no_color() {
    let mut config = EngineConfig::default();
    config.audio.app_tracks = vec![
        app_track("Discord", true),
        app_track("Spotify", false),
        app_track("Firefox", true),
    ];
    let status = after(&[capture(&[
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
            Localized::new("hotkey_unavailable").with("shortcut", "Alt+F10"),
        ),
        alert(Severity::Error, Localized::new("internal_error")),
    ]);
    let config = EngineConfig::default();
    let visible: Vec<&ActiveAlert> = status.alerts.iter().collect();
    let rows = scene(Language::Fr, ReplayPhase::Idle, &status, &config).alerts(&visible);
    let shown: Vec<_> = rows
        .iter()
        .map(|row| (row.gravity, row.fix.is_empty()))
        .collect();
    assert_eq!(shown, [(Gravity::Warning, false), (Gravity::Error, true)]);
    assert!(rows.iter().all(|row| !row.text.is_empty()));
}

#[test]
fn the_quality_is_split_before_its_size() {
    use palaclips_app_core::view::status::quality_summary;
    use palaclips_engine::engine::ReplayEstimate;

    let (status, config) = (AppStatus::default(), EngineConfig::default());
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
    for (language, size) in [
        (Language::Fr, "≈\u{a0}150\u{a0}Mo/min"),
        (Language::En, "≈\u{a0}150\u{a0}MB/min"),
    ] {
        let summary = quality_summary(language, &estimate, &config.video);
        let scene = scene(language, ReplayPhase::Idle, &status, &config);
        let quality = scene.replay(Some(summary.clone()), 0).quality;
        assert_eq!(quality.size, size);
        assert_eq!(format!("{} {}", quality.format, quality.size), summary);
        assert!(quality.label.ends_with(&summary));
        assert_eq!(scene.recording(None, false).quality, Quality::default());
    }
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

#[test]
fn the_empty_list_names_the_shortcut_when_there_is_one() {
    for language in [Language::Fr, Language::En] {
        let (before, after) = empty_hint(language, true);
        assert!(!before.is_empty() && !after.is_empty());
        assert!(!before.contains('{') && !after.contains('}'));
        let (hint, rest) = empty_hint(language, false);
        assert!(!hint.is_empty() && rest.is_empty());
    }
}

#[test]
fn the_leave_dialog_says_what_applying_costs() {
    let change = |page, restarts, recording| PendingChange {
        page,
        restarts,
        recording,
    };
    assert!(!leave_request(Language::Fr, None).open);

    let simple = leave_request(Language::Fr, Some(&[change("nav.audio", false, false)]));
    assert!(simple.open && simple.warning.is_empty() && !simple.restarts);

    let changes = [
        change("nav.status", false, false),
        change("nav.audio", true, false),
        change("nav.capture", false, false),
    ];
    let restarts = leave_request(Language::Fr, Some(&changes));
    let names = ["nav.status", "nav.audio", "nav.capture"].map(|key| text(Language::Fr, key));
    let listed = format!("{}, {} et {}", names[0], names[1], names[2]);
    assert!(restarts.pages.contains(&listed), "{}", restarts.pages);
    assert!(restarts.restarts && !restarts.warning.is_empty());
    assert_ne!(restarts.apply, simple.apply);

    let recording = leave_request(Language::Fr, Some(&[change("nav.audio", true, true)]));
    assert_eq!(recording.apply, simple.apply);
    assert_ne!(recording.warning, restarts.warning);
}

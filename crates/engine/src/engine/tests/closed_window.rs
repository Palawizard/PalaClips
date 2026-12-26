use rsmpeg::avutil::AVRational;

use super::super::pipeline::RecordOutput;
use super::*;
use crate::capture::VideoOutput;
use crate::error::MissingTarget;

fn closed(core: &mut Core, start: impl FnMut(&mut Core) -> Result<()>) {
    core.capture_broke(
        EngineError::CapturedWindowClosed,
        &[Duration::ZERO; 2],
        start,
    );
}

const CLOSED: &str = "captured_window_closed";

fn alerts(received: &Receiver<EngineEvent>) -> Vec<(&'static str, serde_json::Value)> {
    let alerts = received.try_iter().filter_map(|event| match event {
        EngineEvent::Alert { text, .. } => Some((text.code, text.params["reason"]["code"].clone())),
        _ => None,
    });
    alerts.collect()
}

#[test]
fn a_game_that_ends_is_told_once_when_its_window_does_not_come_back() {
    let (mut core, received) = running_core(without_its_window());
    let mut during = Vec::new();
    closed(&mut core, |core| {
        during.extend(said(&received));
        core.start_replay()
    });
    assert_eq!(during, ["levels []", "0 bytes"], "not a word yet");
    assert_eq!(alerts(&received), [("replay_stopped", CLOSED.into())]);
}

#[test]
fn a_recording_cut_by_the_end_of_a_game_is_told_with_the_replay_that_was_armed() {
    for (replay_was_armed, told) in [
        (true, vec!["recording_failed", "replay_stopped"]),
        (false, vec!["recording_failed"]),
    ] {
        let (mut core, received) = running_core(without_its_window());
        core.recording = Some(Recording { replay_was_armed });
        closed(&mut core, Core::start_replay);
        let told: Vec<_> = told.iter().map(|code| (*code, CLOSED.into())).collect();
        assert_eq!(alerts(&received), told);
        assert!(core.recording.is_none() && core.pipeline.is_none());
    }
}

#[test]
fn a_recording_goes_on_in_a_new_file_when_the_window_comes_back() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some(std::env::temp_dir());
    for (replay_was_armed, left) in [(false, "Idle"), (true, "ReplayArmed")] {
        let (mut core, received) = running_core(config.clone());
        core.recording = Some(Recording { replay_was_armed });
        closed(&mut core, start_again);
        let during = said(&received);
        let recording = core.recording.as_ref().expect("still recording");
        assert_eq!(recording.replay_was_armed, replay_was_armed);
        assert!(during.contains(&"encoder_reset".into()), "{during:?}");
        assert!(!during.contains(&"recording_failed".into()), "{during:?}");
        core.stop_recording();
        assert_eq!(said(&received).last().map(String::as_str), Some(left));
    }
}

#[test]
fn a_screen_missing_after_a_closed_window_is_not_told_as_the_window() {
    let (mut core, received) = running_core(without_its_window());
    closed(&mut core, |_| {
        Err(EngineError::TargetNotFound(MissingTarget::PrimaryMonitor))
    });
    let missing = "primary_monitor_missing".into();
    assert_eq!(alerts(&received), [("replay_stopped", missing)]);
}

#[test]
fn a_window_that_opens_again_takes_the_replay_back() {
    let (mut core, received) = running_core(without_its_window());
    closed(&mut core, start_again);
    let back = [
        "levels []",
        "0 bytes",
        "encoder_reset",
        "ReplayArmed",
        "no more encoder_reset",
    ];
    assert_eq!(said(&received), back);
}

#[test]
fn a_clip_cut_by_the_end_of_a_game_is_told_with_the_replay() {
    let (mut core, received) = core_ending_a_clip();
    let mut during = Vec::new();
    closed(&mut core, |_| {
        during.extend(said(&received));
        Err(EngineError::VideoCaptureStopped)
    });
    assert!(!during.contains(&"clip_cut_short".to_owned()), "{during:?}");
    let told = said(&received);
    let alerts: Vec<_> = told
        .iter()
        .filter(|said| *said == "clip_cut_short" || *said == "replay_stopped")
        .collect();
    assert_eq!(alerts, ["clip_cut_short", "replay_stopped"]);
}

#[test]
fn a_recording_encoded_apart_ends_with_the_replay_of_the_same_window() {
    let (mut core, received) = running_core(without_its_window());
    let events = core.events.clone();
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    pipeline.record_output = Some(RecordOutput {
        output: VideoOutput::whose_window_closed(),
        time_base: AVRational { num: 1, den: 60 },
        pending: None,
    });
    let lost = pipeline.second_encoder_lost(&events);
    assert!(matches!(lost, Err(EngineError::CapturedWindowClosed)));
    assert!(received.is_empty());
}

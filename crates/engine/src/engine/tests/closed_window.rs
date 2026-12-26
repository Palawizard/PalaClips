use rsmpeg::avutil::AVRational;

use super::super::pipeline::RecordOutput;
use super::*;
use crate::capture::VideoOutput;

fn closed(core: &mut Core, start: impl FnMut(&mut Core) -> Result<()>) {
    core.capture_broke(
        EngineError::CapturedWindowClosed,
        &[Duration::ZERO; 2],
        start,
    );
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
    let reasons: Vec<_> = received
        .try_iter()
        .filter_map(|event| match event {
            EngineEvent::Alert { text, .. } => {
                Some((text.code, text.params["reason"]["code"].clone()))
            }
            _ => None,
        })
        .collect();
    let told = [("replay_stopped", "captured_window_closed".into())];
    assert_eq!(reasons, told);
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

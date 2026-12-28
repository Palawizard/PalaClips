use super::*;
use crate::config::{AdapterId, AdapterLocation, EncoderChoice};

fn a_card() -> EncoderChoice {
    EncoderChoice::Device(AdapterId {
        vendor: 1,
        device: 2,
        subsystem: 3,
        location: AdapterLocation::Pci([1, 0, 0]),
    })
}

#[test]
fn a_new_recording_quality_never_cuts_the_replay_armed() {
    let (mut core, received) = running_core(without_its_window());
    core.pipeline.as_mut().expect("armed").two_cards = true;
    let mut config = core.config.clone();
    config.record.video = Some(RecordVideo {
        fps: 30,
        ..RecordVideo::from_video(&config.video)
    });
    core.configure(config);
    assert!(core.pipeline.is_some() && !core.restart_pending);
    assert!(said(&received).is_empty());
}

#[test]
fn the_capture_is_on_the_card_of_the_screen_only_beside_a_default_one() {
    let card = a_card();
    let mut pipeline = running_pipeline(&EngineConfig::default());
    for (two_cards, active, expected) in [
        (true, card, true),
        (false, card, false),
        (true, EncoderChoice::Hardware, false),
        (true, EncoderChoice::Cpu, false),
    ] {
        (pipeline.two_cards, pipeline.active) = (two_cards, active);
        assert_eq!(pipeline.on_the_screen_card(), expected);
    }
}

#[test]
fn only_the_last_try_leaves_the_card_of_the_screen() {
    for (on_the_screen_card, kept) in [(true, [true, true, false]), (false, [false; 3])] {
        let (mut core, _received) = stopped_core(without_its_window());
        core.on_the_screen_card = on_the_screen_card;
        let mut seen = Vec::new();
        let tries = [Duration::ZERO; 3];
        let over = core.start_after(EngineError::VideoCaptureStopped, &tries, |core| {
            seen.push(core.keep_the_card);
            Err(EngineError::AdapterUnavailable)
        });
        assert!(matches!(over, Err(EngineError::AdapterUnavailable)));
        assert_eq!(seen, kept);
        assert!(!core.keep_the_card, "the next arming is free");
    }
}

#[test]
fn a_kept_card_is_waited_for_when_the_screen_cannot_be_read() {
    let started = |keep_the_card| {
        let (mut core, _received) = stopped_core(without_its_window());
        core.keep_the_card = keep_the_card;
        core.start_replay()
    };
    assert!(matches!(
        started(true),
        Err(EngineError::AdapterUnavailable)
    ));
    let free = started(false);
    assert!(
        matches!(free, Err(EngineError::TargetNotFound { .. })),
        "{free:?}"
    );
}

#[test]
fn the_card_of_the_capture_is_remembered_for_the_next_start() {
    let (mut core, _received) = stopped_core(without_its_window());
    for expected in [true, false] {
        let mut pipeline = running_pipeline(&core.config);
        (pipeline.two_cards, pipeline.active) = (expected, a_card());
        core.hold(pipeline);
        assert_eq!(core.on_the_screen_card, expected);
    }
}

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
    core.pipeline.as_mut().expect("armed").automatic = true;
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
fn a_card_chosen_in_the_settings_is_not_one_found_by_palaclips() {
    let card = a_card();
    let mut pipeline = running_pipeline(&EngineConfig::default());
    for (automatic, active, expected) in [
        (true, card, true),
        (false, card, false),
        (true, EncoderChoice::Hardware, false),
        (true, EncoderChoice::Cpu, false),
    ] {
        (pipeline.automatic, pipeline.active) = (automatic, active);
        assert_eq!(pipeline.on_another_card(), expected);
    }
}

#[test]
fn only_the_last_try_leaves_the_card_of_the_replay() {
    for (on_another_card, kept) in [(true, [true, true, false]), (false, [false; 3])] {
        let (mut core, _received) = stopped_core(without_its_window());
        core.on_another_card = on_another_card;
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
    let (mut core, _received) = stopped_core(without_its_window());
    core.keep_the_card = true;
    let started = core.start_replay();
    assert!(matches!(started, Err(EngineError::AdapterUnavailable)));
}

#[test]
fn the_card_of_the_capture_is_remembered_for_the_next_start() {
    let (mut core, _received) = stopped_core(without_its_window());
    for expected in [true, false] {
        let mut pipeline = running_pipeline(&core.config);
        (pipeline.automatic, pipeline.active) = (expected, a_card());
        core.hold(pipeline);
        assert_eq!(core.on_another_card, expected);
    }
}

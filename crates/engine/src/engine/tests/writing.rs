use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avutil::AVRational;

use super::super::pipeline::RecordOutput;
use super::*;
use crate::capture::VideoOutput;

#[test]
fn the_end_of_a_game_never_cuts_a_video_being_written() {
    let (mut core, received) = running_core(without_its_window());
    core.recording = Some(Recording {
        replay_was_armed: true,
    });
    core.end_replay();
    assert!(said(&received).is_empty() && core.pipeline.is_some());

    let (mut core, received) = core_ending_a_clip();
    core.end_replay();
    assert!(said(&received).is_empty() && core.pipeline.is_some());

    let (mut core, received) = running_core(without_its_window());
    core.end_replay();
    assert_eq!(said(&received), ["Idle"]);
}

#[test]
fn a_replay_that_cannot_be_kept_before_a_recording_is_told() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some(std::env::temp_dir());
    config.record.include_replay = true;
    let mut video = RecordVideo::from_video(&config.video);
    video.fps = 30;
    config.record.video = Some(video);
    let (mut core, received) = running_core(config);
    core.start_recording();
    let told = said(&received);
    assert_eq!(told[0], "clip_save_failed", "{told:?}");
}

#[test]
fn a_stopped_encoder_is_the_reason_given_for_the_cut() {
    let (mut core, received) = running_core(without_its_window());
    let back = core.recover(
        EngineError::VideoEncoderStopped,
        &[Duration::ZERO],
        |core| {
            core.pipeline = Some(running_pipeline(&core.config));
            Ok(())
        },
    );
    assert!(back.is_ok());
    let reason = received.try_iter().find_map(|event| match event {
        EngineEvent::Alert { text, .. } if text.code == "encoder_reset" => {
            Some(text.params["reason"]["code"].clone())
        }
        _ => None,
    });
    assert_eq!(reason, Some("video_encoder_stopped".into()));
}

fn reason_of(received: &Receiver<EngineEvent>, code: &str) -> Option<serde_json::Value> {
    received.try_iter().find_map(|event| match event {
        EngineEvent::Alert { text, .. } if text.code == code => {
            Some(text.params["reason"]["code"].clone())
        }
        _ => None,
    })
}

#[test]
fn each_encoder_that_fails_is_named_as_the_reason() {
    let (mut core, received) = running_core(without_its_window());
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    pipeline.capture = VideoCapture::whose_encoder_failed();
    let lost = pipeline.stream_lost(0);
    assert!(matches!(lost, EngineError::VideoEncoderStopped), "{lost}");

    pipeline.record_output = Some(RecordOutput {
        output: VideoOutput::whose_encoder_failed(),
        time_base: AVRational { num: 1, den: 60 },
        pending: None,
    });
    let events = core.events.clone();
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    pipeline.second_encoder_lost(&events).expect("ended");
    let reason = reason_of(&received, "recording_failed");
    assert_eq!(reason, Some("video_encoder_stopped".into()));
}

#[test]
fn a_clip_being_saved_is_finished_before_the_engine_ends() {
    let (mut core, _received) = stopped_core(EngineConfig::default());
    let written = Arc::new(AtomicBool::new(false));
    let save = written.clone();
    core.keep_save(std::thread::spawn(|| {}));
    core.keep_save(std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        save.store(true, Ordering::Relaxed);
    }));
    let (commands, orders) = bounded(1);
    commands.send(Command::Shutdown).expect("shutdown");
    core.run(&orders);
    assert!(written.load(Ordering::Relaxed));
}

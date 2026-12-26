use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use rsmpeg::avutil::AVRational;

use super::super::pipeline::RecordOutput;
use super::*;
use crate::capture::VideoOutput;
use crate::replay::{PacketRing, ReplayPacket, packet};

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
    core.writers.keep(std::thread::spawn(|| {}));
    core.writers.keep(std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        save.store(true, Ordering::Relaxed);
    }));
    let (commands, orders) = bounded(1);
    commands.send(Command::Shutdown).expect("shutdown");
    core.run(&orders);
    assert!(written.load(Ordering::Relaxed));
}

fn core_with_a_replay_in_memory(name: &str) -> (Core, Receiver<EngineEvent>, PathBuf) {
    let clips = std::env::temp_dir().join(format!("palaclips-{name}-{}", std::process::id()));
    let mut config = without_its_window();
    config.storage.clips_dir = Some(clips.clone());
    config.replay.after_secs = 0;
    config.record.include_replay = true;
    let mut video = RecordVideo::from_video(&config.video);
    video.fps = 30;
    config.record.video = Some(video);
    let (mut core, received) = running_core(config);
    let mut ring = PacketRing::new(Hns(60 * HNS_PER_SECOND));
    for second in 0..5 {
        let pts = Hns(second * HNS_PER_SECOND);
        ring.push(ReplayPacket::in_ram(packet(b"picture", second), pts, true));
    }
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    pipeline.rings = vec![ring];
    pipeline.time_bases = vec![AVRational { num: 1, den: 1 }];
    (core, received, clips)
}

#[test]
fn a_saved_replay_is_waited_for_and_told_when_its_file_fails() {
    let (mut core, received, clips) = core_with_a_replay_in_memory("saved-replay");
    core.save_replay();
    core.disarm();
    assert_eq!(core.writers.count(), 1);
    core.writers.finish();
    let told = said(&received);
    assert!(told.contains(&"clip_save_failed".into()), "{told:?}");
    std::fs::remove_dir_all(clips).ok();
}

#[test]
fn the_replay_saved_before_a_recording_is_waited_for() {
    let (mut core, _received, clips) = core_with_a_replay_in_memory("replay-first");
    core.start_recording();
    core.disarm();
    assert_eq!(core.writers.count(), 1);
    core.writers.finish();
    std::fs::remove_dir_all(clips).ok();
}

#[test]
fn a_recording_and_a_longer_clip_that_just_ended_are_waited_for() {
    let (mut core, _received) = running_core(without_its_window());
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    pipeline.recorder = Some(Recorder::without_a_file());
    core.recording = Some(Recording {
        replay_was_armed: true,
    });
    core.stop_recording();
    core.disarm();
    assert_eq!(core.writers.count(), 1);

    let (mut core, _received) = core_ending_a_clip();
    core.finish_clip();
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    let (events, commands) = (bounded(EVENT_QUEUE).0, bounded(1).1);
    pipeline.pump(&commands, &events).ok();
    core.disarm();
    assert_eq!(core.writers.count(), 1);
}

#[test]
fn a_recording_started_with_the_replay_off_never_says_that_it_is_armed() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some(std::env::temp_dir());
    let (mut core, received) = stopped_core(config);
    core.start_recording_with(start_again);
    core.recording_ended();
    assert_eq!(said(&received), ["Recording", "Idle"]);

    core.start_recording_with(|_| Err(EngineError::VideoCaptureStopped));
    assert_eq!(said(&received), ["replay_arm_failed"]);
    assert!(core.recording.is_none());
}

#[test]
fn the_end_of_a_game_waits_for_the_recording_in_the_queue_of_the_engine() {
    let (mut core, received) = running_core(without_its_window());
    core.recording = Some(Recording {
        replay_was_armed: true,
    });
    let (commands, orders) = bounded(3);
    for command in [
        Command::EndReplay,
        Command::StopRecording,
        Command::Shutdown,
    ] {
        commands.send(command).expect("order");
    }
    core.run(&orders);
    assert_eq!(said(&received), ["ReplayArmed", "Idle"]);
}

#[test]
fn a_recording_that_has_just_started_is_not_cut_by_an_order_to_disarm() {
    let (mut core, received) = running_core(without_its_window());
    core.recording = Some(Recording {
        replay_was_armed: true,
    });
    let (commands, orders) = bounded(3);
    for command in [Command::Disarm, Command::StopRecording, Command::Shutdown] {
        commands.send(command).expect("order");
    }
    core.run(&orders);
    let expected = ["replay_not_disarmed", "ReplayArmed", "Idle"];
    assert_eq!(said(&received), expected);
}

#[test]
fn a_game_that_ends_during_a_calibration_leaves_the_replay_disarmed() {
    let (mut core, received) = running_core(without_its_window());
    let (reply, _answer) = bounded(1);
    core.calibration = Some(PendingCalibration {
        reply,
        config: without_its_window(),
        was_armed: true,
        cut: None,
    });
    let (commands, orders) = bounded(3);
    let failed = Err(EngineError::Audio("no device".into()));
    for command in [
        Command::EndReplay,
        Command::FinishCalibration(failed),
        Command::Shutdown,
    ] {
        commands.send(command).expect("order");
    }
    core.run(&orders);
    assert_eq!(said(&received), ["Idle"]);
}

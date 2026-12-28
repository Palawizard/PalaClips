use std::sync::Arc;

use parking_lot::Mutex;

use super::calibrating::PendingCalibration;
use super::control::Recording;
use super::pipeline::{Pipeline, PostRoll};
use super::recovery::RECOVERY_DELAYS;
use super::*;
use crate::awake::AwakeWatch;
use crate::capture::VideoCapture;
use crate::clock::HNS_PER_SECOND;
use crate::config::{CaptureTarget, RecordVideo, VideoCodec};
use crate::encode::EncoderInfo;
use crate::events::EngineState;
use crate::foreground::CurrentGame;
use crate::record::Recorder;
use crate::replay::PostRollCut;

mod closed_window;
mod writing;

fn stopped_core(config: EngineConfig) -> (Core, Receiver<EngineEvent>) {
    let (events, received) = bounded(EVENT_QUEUE);
    let (commands, _commands) = bounded(COMMAND_QUEUE);
    let core = Core {
        config,
        events,
        pipeline: None,
        level_rate: LevelRate::Off,
        performance: None,
        commands,
        calibration: None,
        recording: None,
        restart_pending: false,
        tries: Tries::default(),
        on_the_screen_card: false,
        keep_the_card: false,
        writers: Writers::default(),
    };
    (core, received)
}

#[test]
fn a_restart_only_says_that_the_replay_stopped_when_it_cannot_start_again() {
    let (core, received) = stopped_core(EngineConfig::default());
    core.restarted(Ok(()));
    assert!(received.is_empty());
    core.restarted(Err(EngineError::NoVideoEncoder));
    let said: Vec<EngineEvent> = received.try_iter().collect();
    let [
        EngineEvent::StateChanged {
            state: EngineState::Idle,
        },
        EngineEvent::Alert { text, .. },
    ] = said.as_slice()
    else {
        panic!("{said:?}");
    };
    assert_eq!(text.code, "replay_arm_failed");
}

fn running_pipeline(config: &EngineConfig) -> Pipeline {
    let capture = VideoCapture::without_a_screen();
    Pipeline {
        video: capture.stream().clone(),
        capture,
        tracks: Vec::new(),
        specs: Vec::new(),
        sound_packet: config.audio.codec.packet(),
        time_bases: Vec::new(),
        receivers: Vec::new(),
        alerts: Vec::new(),
        meters: Vec::new(),
        level_interval: None,
        next_levels: Hns::ZERO,
        rings: Vec::new(),
        spool: None,
        game: Arc::new(Mutex::new(CurrentGame::of(config))),
        _foreground: None,
        next_stats: Hns::now() + Hns(60 * HNS_PER_SECOND),
        awake: AwakeWatch::new(Hns::now()),
        recorder: None,
        pending_record: None,
        record_output: None,
        active: crate::config::EncoderChoice::Cpu,
        two_cards: false,
        post_roll: None,
        encoder: EncoderInfo {
            adapter: None,
            name: "h264_mf".into(),
            description: String::new(),
            codec: VideoCodec::H264,
            hardware: false,
            failure: None,
        },
        performance: None,
        writers: Writers::default(),
    }
}

fn running_core(config: EngineConfig) -> (Core, Receiver<EngineEvent>) {
    let (mut core, received) = stopped_core(config);
    core.pipeline = Some(running_pipeline(&core.config));
    (core, received)
}

fn said(received: &Receiver<EngineEvent>) -> Vec<String> {
    said_and_missed(received).0
}

fn said_and_missed(received: &Receiver<EngineEvent>) -> (Vec<String>, Vec<String>) {
    let mut missed = Vec::new();
    let said = received.try_iter().map(|event| match event {
        EngineEvent::Alert { text, .. } if text.code == "replay_arm_failed" => {
            let exe = text.params["reason"]["params"]["exe"].as_str();
            missed.push(exe.unwrap_or_default().to_owned());
            text.code.to_owned()
        }
        EngineEvent::StateChanged { state } => format!("{state:?}"),
        EngineEvent::Alert { text, .. } => text.code.to_owned(),
        EngineEvent::AlertCleared { code } => format!("no more {code}"),
        EngineEvent::PostRoll { ends_in_secs } => format!("clip {ends_in_secs:?}"),
        EngineEvent::AudioLevels { levels } => format!("levels {levels:?}"),
        EngineEvent::ReplayStats { bytes, .. } => format!("{bytes} bytes"),
        other => format!("{other:?}"),
    });
    (said.collect(), missed)
}

fn without_its_window() -> EngineConfig {
    EngineConfig {
        capture: CaptureTarget::Window {
            exe_name: "palaclips-never-started.exe".into(),
            title_hint: None,
        },
        ..EngineConfig::default()
    }
}

const OTHER_WINDOW: &str = "palaclips-not-there-either.exe";

fn on_another_window() -> EngineConfig {
    let mut config = without_its_window();
    if let CaptureTarget::Window { exe_name, .. } = &mut config.capture {
        *exe_name = OTHER_WINDOW.into();
    }
    config
}

#[test]
fn a_restart_that_waited_for_the_end_of_a_file_says_once_that_it_failed() {
    let failed = ["Idle", "replay_arm_failed"];
    let (mut core, received) = stopped_core(without_its_window());
    core.restart_pending = true;
    core.recording = Some(Recording {
        replay_was_armed: true,
    });
    core.recording_ended();
    assert_eq!(said(&received), ["ReplayArmed", failed[0], failed[1]]);
    assert!(!core.restart_pending);

    core.restart_pending = true;
    core.post_roll_ended();
    assert_eq!(said(&received), ["clip None", failed[0], failed[1]]);
    assert!(!core.restart_pending);
}

#[test]
fn a_capture_that_breaks_is_only_said_to_be_stopped_once_every_try_failed() {
    let tries = [Duration::ZERO; 2];
    let (mut core, received) = stopped_core(without_its_window());
    let given_up = core.recover(EngineError::VideoCaptureStopped, &tries, |_| {
        Err(EngineError::NoVideoEncoder)
    });
    assert!(
        matches!(given_up, Err(EngineError::NoVideoEncoder)),
        "what still prevents it"
    );
    assert_eq!(said(&received), ["encoder_reset", "Idle"]);

    core.recording = Some(Recording {
        replay_was_armed: true,
    });
    let given_up = core.recover(EngineError::NoVideoEncoder, &tries, Core::start_replay);
    assert!(given_up.is_err());
    let cut = ["encoder_reset", "Idle"];
    assert_eq!(said(&received), cut, "the file ends at the cut");
    assert!(core.recording.is_none());
}

#[test]
fn a_replay_that_starts_again_loses_its_memory_without_a_stop() {
    let lost = ["levels []", "0 bytes"];
    let (mut core, received) = running_core(without_its_window());
    core.restart();
    let failed = [lost[0], lost[1], "Idle", "replay_arm_failed"];
    assert_eq!(said(&received), failed);

    let (mut core, received) = running_core(without_its_window());
    let given_up = core.recover(
        EngineError::NoVideoEncoder,
        &[Duration::ZERO],
        Core::start_replay,
    );
    assert!(given_up.is_err());
    let cut = ["encoder_reset", lost[0], lost[1], "Idle"];
    assert_eq!(said(&received), cut);

    let (mut core, received) = running_core(without_its_window());
    core.disarm();
    assert_eq!(said(&received), ["Idle"]);
}

#[test]
fn a_replay_back_from_a_long_sleep_is_silent_and_what_a_sleep_cut_is_told() {
    let lost = ["levels []", "0 bytes"];
    let mut config = without_its_window();
    config.storage.clips_dir = Some(std::env::temp_dir());
    let replay = Hns(i64::from(config.replay.duration_secs) * HNS_PER_SECOND);
    for (pause, recording, told) in [
        (replay, false, None),
        (replay - Hns(1), false, Some("encoder_reset")),
        (replay, true, Some("encoder_reset")),
    ] {
        let (mut core, received) = running_core(config.clone());
        core.recording = recording.then_some(Recording {
            replay_was_armed: true,
        });
        let asleep = EngineError::PcWasAsleep(pause);
        let back = core.recover(asleep, &[Duration::ZERO], |core| {
            core.pipeline = Some(running_pipeline(&core.config));
            Ok(())
        });
        assert!(back.is_ok());
        let state = if recording {
            "Recording"
        } else {
            "ReplayArmed"
        };
        let expected = told.into_iter().chain(lost);
        let expected = expected.chain([state, "no more encoder_reset"]);
        assert_eq!(said(&received), expected.collect::<Vec<_>>());
    }
}

fn said_after_a_day_asleep(during: PostRoll) -> Vec<String> {
    let (mut core, received) = running_core(without_its_window());
    core.pipeline.as_mut().expect("pipeline").post_roll = Some(during);
    let a_day = Hns(86_400 * HNS_PER_SECOND);
    let back = core.recover(EngineError::PcWasAsleep(a_day), &[Duration::ZERO], |core| {
        core.pipeline = Some(running_pipeline(&core.config));
        Ok(())
    });
    assert!(back.is_ok());
    said(&received)
}

#[test]
fn a_clip_cut_by_a_sleep_is_told_unless_it_was_over_or_had_failed() {
    let clip = |recorder, newest| PostRoll {
        recorder,
        cut: PostRollCut::new(Hns(1), vec![newest]),
    };
    let told = said_after_a_day_asleep(clip(Recorder::without_a_file(), Hns::ZERO));
    assert_eq!(told[..3], ["encoder_reset", "clip_cut_short", "clip None"]);
    let over = said_after_a_day_asleep(clip(Recorder::without_a_file(), Hns(1)));
    assert_eq!(over[0], "clip None");
    let failed = said_after_a_day_asleep(clip(Recorder::that_failed(), Hns::ZERO));
    assert_eq!(failed[0], "clip None");
}

#[test]
fn a_clip_cut_by_a_capture_that_is_given_up_is_told_once() {
    let told = |error, delays: &[Duration]| {
        let (mut core, received) = core_ending_a_clip();
        core.capture_broke(error, delays, |_| Err(EngineError::VideoCaptureStopped));
        said(&received)
            .iter()
            .filter(|code| *code == "clip_cut_short")
            .count()
    };
    assert_eq!(told(EngineError::NoVideoEncoder, &[Duration::ZERO]), 1);
    assert_eq!(told(EngineError::VideoCaptureStopped, &[]), 1);
    assert_eq!(told(EngineError::VideoCaptureStopped, &[Duration::ZERO]), 1);
}

fn pipeline_that_slept() -> Pipeline {
    let mut pipeline = running_pipeline(&without_its_window());
    pipeline.awake = AwakeWatch::new(Hns::now() - Hns::from_millis(60_000));
    pipeline
}

#[test]
fn the_loop_stops_after_a_sleep_whatever_it_sees_first() {
    let (events, received) = bounded(EVENT_QUEUE);
    let (_commands, commands) = bounded(COMMAND_QUEUE);
    let asleep = |error: Option<EngineError>| matches!(error, Some(EngineError::PcWasAsleep(_)));
    let mut pipeline = pipeline_that_slept();
    assert!(asleep(pipeline.pump(&commands, &events).err()));
    assert!(asleep(Some(pipeline_that_slept().stream_lost(0))));
    let second = pipeline_that_slept().second_encoder_lost(&events);
    assert!(asleep(second.err()));
    assert!(received.is_empty(), "the recording goes on in a new file");
}

#[test]
fn a_stream_lost_by_an_awake_pc_is_said_as_such() {
    let (events, received) = bounded(EVENT_QUEUE);
    let mut pipeline = running_pipeline(&without_its_window());
    let lost = pipeline.stream_lost(0);
    assert!(matches!(lost, EngineError::VideoCaptureStopped));
    let ended = pipeline.second_encoder_lost(&events);
    assert!(matches!(ended, Ok(Command::RecordingEnded)));
    assert_eq!(said(&received), ["recording_failed"]);
}

#[test]
fn a_recording_goes_on_after_a_cut_and_leaves_what_ran_before_it() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some(std::env::temp_dir());
    let lost = ["levels []", "0 bytes"];
    let over = "no more encoder_reset";
    for (recording, left) in [
        (None, ""),
        (Some(false), "Idle"),
        (Some(true), "ReplayArmed"),
    ] {
        let (mut core, received) = running_core(config.clone());
        core.recording = recording.map(|replay_was_armed| Recording { replay_was_armed });
        let mut tries = 0;
        let back = core.recover(EngineError::NoVideoEncoder, &[Duration::ZERO; 3], |core| {
            tries += 1;
            if tries == 1 {
                return Err(EngineError::NoVideoEncoder);
            }
            core.pipeline = Some(running_pipeline(&core.config));
            Ok(())
        });
        assert!(back.is_ok() && tries == 2, "{tries} tries");
        let pipeline = core.pipeline.as_ref().expect("pipeline");
        assert_eq!(pipeline.pending_record.is_some(), recording.is_some());
        let heard = said(&received);
        if recording.is_none() {
            let replay = ["encoder_reset", lost[0], lost[1], "ReplayArmed", over];
            assert_eq!(heard, replay);
            continue;
        }
        let cut = ["encoder_reset", lost[0], lost[1], "Recording", over];
        assert_eq!(heard, cut);
        core.recording_ended();
        assert_eq!(said(&received), [left]);
    }
}

#[test]
fn a_recording_stopped_during_a_cut_does_not_start_again() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some(std::env::temp_dir());
    for (replay_was_armed, left) in [(false, "Idle"), (true, "ReplayArmed")] {
        let (mut core, received) = running_core(config.clone());
        core.recording = Some(Recording { replay_was_armed });
        let mut during = Vec::new();
        core.recover(
            EngineError::VideoCaptureStopped,
            &[Duration::ZERO],
            |core| {
                during = said(&received);
                start_again(core)
            },
        )
        .expect("back");
        let shown = during
            .iter()
            .any(|said| said == "ReplayArmed" || said == "Idle");
        assert!(!shown, "still recording for the app: {during:?}");

        core.stop_recording();
        assert_eq!(said(&received).last().map(String::as_str), Some(left));
        let unfinished = core
            .pipeline
            .as_ref()
            .map(|now| now.pending_record.is_some());
        assert_eq!(unfinished, replay_was_armed.then_some(false));
        assert!(core.recording.is_none());
    }
}

#[test]
fn a_recording_refused_after_a_cut_leaves_no_replay_that_nobody_started() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some("palaclips-never-there".into());
    for (replay_was_armed, heard) in [
        (false, vec!["recording_failed", "Idle"]),
        (true, vec!["recording_failed", "ReplayArmed"]),
    ] {
        let (mut core, received) = running_core(config.clone());
        core.record_again(replay_was_armed);
        assert_eq!(said(&received), heard);
        assert_eq!(core.pipeline.is_some(), replay_was_armed);
    }
}

#[test]
fn a_replay_back_without_its_recording_still_says_what_the_cut_lost() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some("palaclips-never-there".into());
    let over = "no more encoder_reset";
    for (replay_was_armed, refused) in [
        (
            true,
            vec!["recording_failed", "ReplayArmed", over, "replay_restarted"],
        ),
        (false, vec!["recording_failed", "Idle", over]),
    ] {
        let (mut core, received) = running_core(config.clone());
        core.recording = Some(Recording { replay_was_armed });
        core.capture_broke(
            EngineError::VideoCaptureStopped,
            &[Duration::ZERO],
            start_again,
        );
        let heard = said(&received);
        assert_eq!(heard[heard.len() - refused.len()..], refused);
        assert_eq!(core.pipeline.is_some(), replay_was_armed);
    }
}

#[test]
fn a_calibration_that_loses_its_capture_fails_and_arms_only_a_replay_that_was_armed() {
    for (was_armed, works_at, tries, heard) in [
        (false, 1, 0, vec!["Idle"]),
        (true, 2, 2, vec!["Idle", "ReplayArmed"]),
        (true, 4, 3, vec!["Idle", "replay_arm_failed"]),
    ] {
        let (mut core, received) = running_core(without_its_window());
        let (reply, answer) = crossbeam_channel::bounded(1);
        core.calibration = Some(PendingCalibration {
            reply,
            config: without_its_window(),
            was_armed,
            cut: None,
        });
        let error = EngineError::VideoCaptureStopped;
        core.capture_broke(error, &[Duration::ZERO], |_| panic!("the replay started"));
        assert_eq!(said(&received), ["levels []", "0 bytes"]);
        assert!(core.pipeline.is_none());

        let mut tried = 0;
        core.end_calibration(Ok(()), &[Duration::ZERO; 3], |core| {
            tried += 1;
            if tried == 1 {
                let failed = answer.try_recv().expect("the answer does not wait");
                assert!(matches!(failed, Err(EngineError::VideoCaptureStopped)));
            }
            if tried < works_at {
                return Err(EngineError::VideoCaptureStopped);
            }
            start_again(core)
        });
        assert_eq!(tried, tries);
        assert_eq!(core.pipeline.is_some(), was_armed && tries >= works_at);
        assert_eq!(said(&received), heard);
    }
}

#[test]
fn a_calibration_without_its_sound_says_why_and_stops_its_capture() {
    let (mut core, received) = running_core(without_its_window());
    let (reply, answer) = bounded(1);
    core.calibration = Some(PendingCalibration {
        reply,
        config: without_its_window(),
        was_armed: false,
        cut: None,
    });
    core.finish_calibration(Err(EngineError::Audio("no device".into())));
    let failed = answer.try_recv().expect("answer");
    assert!(matches!(failed, Err(EngineError::Audio(_))));
    assert_eq!(said(&received), ["Idle"]);
    assert!(core.pipeline.is_none());
}

#[test]
fn a_calibration_that_kept_its_capture_arms_the_replay_again_in_one_try() {
    for (works, heard) in [
        (true, ["Idle", "ReplayArmed"]),
        (false, ["Idle", "replay_arm_failed"]),
    ] {
        let (mut core, received) = running_core(without_its_window());
        let (reply, answer) = bounded(1);
        core.calibration = Some(PendingCalibration {
            reply,
            config: without_its_window(),
            was_armed: true,
            cut: None,
        });
        let mut tried = 0;
        let unheard = Err(EngineError::Audio("no device".into()));
        core.end_calibration(unheard, &[Duration::ZERO; 3], |core| {
            tried += 1;
            assert!(core.pipeline.is_none(), "the capture of the calibration");
            assert!(answer.try_recv().expect("answered first").is_err());
            if !works {
                return Err(EngineError::VideoCaptureStopped);
            }
            start_again(core)
        });
        assert_eq!(tried, 1);
        assert_eq!(core.pipeline.is_some(), works);
        assert_eq!(said(&received), heard);
    }
}

fn start_again(core: &mut Core) -> Result<()> {
    core.pipeline = Some(running_pipeline(&core.config));
    Ok(())
}

#[test]
fn a_cut_only_stops_the_replay_when_it_cannot_start_again() {
    let tries = [Duration::ZERO; 2];
    let cut = ["encoder_reset", "levels []", "0 bytes"];
    let (mut core, received) = running_core(without_its_window());
    core.capture_broke(EngineError::VideoCaptureStopped, &tries, start_again);
    let over = "no more encoder_reset";
    let back = [cut[0], cut[1], cut[2], "ReplayArmed", over];
    assert_eq!(said(&received), back);
    assert!(core.pipeline.is_some());

    let (mut core, received) = running_core(without_its_window());
    core.capture_broke(EngineError::VideoCaptureStopped, &tries, Core::start_replay);
    let stopped = [cut[0], cut[1], cut[2], "Idle", over, "replay_stopped"];
    assert_eq!(said(&received), stopped);

    let (mut core, received) = running_core(without_its_window());
    core.capture_broke(EngineError::NoVideoEncoder, &tries, |_| panic!("no use"));
    assert_eq!(said(&received), [over, "replay_stopped", "Idle"]);
    assert!(core.pipeline.is_none());
}

#[test]
fn a_recording_that_cannot_go_on_after_a_cut_is_said_to_be_over() {
    let over = "no more encoder_reset";
    for (replay_was_armed, heard) in [
        (false, vec![over, "recording_failed", "Idle"]),
        (
            true,
            vec![over, "recording_failed", "replay_stopped", "Idle"],
        ),
    ] {
        let (mut core, received) = running_core(without_its_window());
        core.recording = Some(Recording { replay_was_armed });
        core.capture_broke(EngineError::VideoCaptureStopped, &[], |_| panic!("no try"));
        assert_eq!(said(&received), heard);
        assert!(core.recording.is_none() && core.pipeline.is_none());

        let (mut core, received) = running_core(without_its_window());
        core.recording = Some(Recording { replay_was_armed });
        let tries = [Duration::ZERO; 2];
        core.capture_broke(EngineError::VideoCaptureStopped, &tries, Core::start_replay);
        let cut = ["encoder_reset", "levels []", "0 bytes", "Idle"];
        let told = &heard[..heard.len() - 1];
        assert_eq!(said(&received), [&cut[..], told].concat());
    }
}

#[test]
fn the_engine_hands_a_cut_over_instead_of_stopping() {
    let (commands, asked) = bounded(1);
    let (reply, answer) = bounded(1);
    let (kept, alerts) = bounded(0);
    let engine = std::thread::spawn(move || {
        let (mut core, _received) = running_core(without_its_window());
        let pipeline = core.pipeline.as_mut().expect("pipeline");
        pipeline.receivers = vec![bounded(0).1];
        pipeline.alerts = vec![alerts];
        pipeline.next_stats = Hns::now() + Hns::from_millis(60_000);
        core.calibration = Some(PendingCalibration {
            reply,
            config: without_its_window(),
            was_armed: false,
            cut: None,
        });
        core.run(&asked);
    });
    let patience = Duration::from_secs(20);
    let event = EngineEvent::PostRoll { ends_in_secs: None };
    while !matches!(
        kept.send_timeout(event.clone(), patience),
        Err(crossbeam_channel::SendTimeoutError::Disconnected(_))
    ) {}
    commands
        .send(Command::FinishCalibration(Ok(())))
        .expect("the engine still listens");
    let failed = answer.recv_timeout(patience).expect("answer");
    assert!(matches!(failed, Err(EngineError::VideoCaptureStopped)));
    drop(commands);
    engine.join().expect("engine");
}

#[test]
fn the_engine_tries_to_start_again_after_a_cut() {
    let (commands, asked) = bounded(1);
    let (kept, heard) = bounded(1);
    let engine = std::thread::spawn(move || {
        let (mut core, received) = running_core(without_its_window());
        let pipeline = core.pipeline.as_mut().expect("pipeline");
        pipeline.receivers = vec![bounded(0).1];
        pipeline.next_stats = Hns::now() + Hns::from_millis(60_000);
        // One try is left: each of them opens every encoder of the machine.
        (1..RECOVERY_DELAYS.len()).for_each(|_| core.tries.one_more());
        core.tries.is_back();
        kept.send(received).expect("events");
        core.run(&asked);
    });
    let patience = Duration::from_secs(60);
    let received = heard.recv_timeout(patience).expect("events");
    let next_alert = || loop {
        if let EngineEvent::Alert { text, .. } = received.recv_timeout(patience).expect("alert") {
            return (text.code, text.params["reason"]["code"].clone());
        }
    };
    let (cut, why_cut) = next_alert();
    let (stopped, why_stopped) = next_alert();
    assert_eq!((cut, stopped), ("encoder_reset", "replay_stopped"));
    assert_ne!(why_stopped, why_cut, "the replay was not started again");
    drop(commands);
    engine.join().expect("engine");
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
fn a_capture_that_falls_after_every_start_ends_up_stopped() {
    let (mut core, received) = running_core(without_its_window());
    let back = [
        "encoder_reset",
        "levels []",
        "0 bytes",
        "ReplayArmed",
        "no more encoder_reset",
    ];
    for _ in 0..2 {
        let tries = [Duration::ZERO; 2];
        core.capture_broke(EngineError::VideoCaptureStopped, &tries, start_again);
        assert_eq!(said(&received), back);
    }
    let tries = [Duration::ZERO; 2];
    core.capture_broke(EngineError::VideoCaptureStopped, &tries, start_again);
    let over = ["no more encoder_reset", "replay_stopped", "Idle"];
    assert_eq!(said(&received), over);
    assert!(core.pipeline.is_none());
}

#[test]
fn a_stop_or_a_new_source_from_the_user_gives_every_try_back() {
    let tries = [Duration::ZERO; 1];
    let asked: [fn(&mut Core); 2] = [Core::disarm, |core| core.configure(on_another_window())];
    for ask in asked {
        let (mut core, received) = running_core(without_its_window());
        core.capture_broke(EngineError::VideoCaptureStopped, &tries, start_again);
        assert!(core.pipeline.is_some());
        ask(&mut core);
        core.pipeline = Some(running_pipeline(&core.config));
        said(&received);
        core.capture_broke(EngineError::VideoCaptureStopped, &tries, start_again);
        assert!(core.pipeline.is_some(), "{:?}", said(&received));
    }
}

fn core_ending_a_clip() -> (Core, Receiver<EngineEvent>) {
    let (mut core, received) = running_core(without_its_window());
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    pipeline.post_roll = Some(PostRoll {
        recorder: Recorder::without_a_file(),
        cut: PostRollCut::new(Hns(1), vec![Hns::ZERO]),
    });
    (core, received)
}

#[test]
fn a_new_source_waits_for_the_end_of_a_clip() {
    let failed = ["levels []", "0 bytes", "Idle", "replay_arm_failed"];
    let (mut core, received) = core_ending_a_clip();
    core.configure(on_another_window());
    assert!(said(&received).is_empty(), "the clip goes on");
    assert!(core.restart_pending && core.post_roll_running());
    core.pipeline.as_mut().expect("pipeline").post_roll = None;
    core.post_roll_ended();
    let (after, missed) = said_and_missed(&received);
    assert_eq!(missed, [OTHER_WINDOW]);
    assert_eq!(after[0], "clip None");
    assert_eq!(after[1..], failed);
}

#[test]
fn a_restart_waits_for_both_the_file_and_the_clip() {
    let recording = || {
        Some(Recording {
            replay_was_armed: true,
        })
    };
    let (mut core, received) = core_ending_a_clip();
    core.restart_pending = true;
    core.recording = recording();
    core.recording_ended();
    assert_eq!(said(&received), ["ReplayArmed"]);
    assert!(core.restart_pending, "the clip goes on");

    core.recording = recording();
    core.post_roll_ended();
    assert_eq!(said(&received), ["clip None"]);
    assert!(core.restart_pending, "the file goes on");
}

#[test]
fn a_replay_stopped_during_a_clip_says_that_the_clip_is_over() {
    let (mut core, received) = core_ending_a_clip();
    core.disarm();
    assert_eq!(said(&received), ["clip None", "Idle"]);
}

#[test]
fn a_new_source_restarts_the_replay_at_once_or_after_the_file() {
    let failed = ["levels []", "0 bytes", "Idle", "replay_arm_failed"];
    let (mut core, received) = running_core(without_its_window());
    core.configure(on_another_window());
    let (now, missed) = said_and_missed(&received);
    assert_eq!(now, failed);
    assert_eq!(missed, [OTHER_WINDOW]);

    let (mut core, received) = running_core(without_its_window());
    core.recording = Some(Recording {
        replay_was_armed: true,
    });
    core.configure(on_another_window());
    assert!(said(&received).is_empty(), "the file goes on");
    assert!(core.pipeline.is_some() && core.recording.is_some());
    core.recording_ended();
    let (after, missed) = said_and_missed(&received);
    assert_eq!(missed, [OTHER_WINDOW]);
    assert_eq!(after[0], "ReplayArmed", "the file is over");
    assert_eq!(after[1..], failed);
    assert!(!core.restart_pending);
}

#[test]
fn a_renamed_track_keeps_the_capture_running() {
    let (mut core, received) = running_core(without_its_window());
    let mut renamed = without_its_window();
    renamed.audio.full_mix_label = Some("Tout".into());
    core.configure(renamed);
    let events: Vec<EngineEvent> = received.try_iter().collect();
    assert!(matches!(events[..], [EngineEvent::TracksRenamed { .. }]));
    assert!(core.pipeline.is_some());
}

#[test]
fn a_clip_without_a_game_follows_the_language_after_a_change() {
    let french = EngineConfig::default();
    let mut english = french.clone();
    english.audio.default_names.desktop = "Desktop".into();
    let (mut core, _received) = stopped_core(french.clone());
    assert_eq!(core.game_name(None), "Bureau");
    core.configure(english);
    assert_eq!(core.game_name(None), "Desktop");
    core.configure(french);
    assert_eq!(core.game_name(None), "Bureau");
}

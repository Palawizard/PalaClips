use super::*;
use crate::config::{AppTrack, GameSettings};
use crate::foreground::ForegroundWindow;

#[test]
fn the_game_track_follows_the_sorted_apps() {
    let config = EngineConfig {
        games: GameSettings {
            always: vec!["DeltaForceClient-Win64-Shipping.exe".into()],
            ignored: vec!["Tools3000.exe".into()],
        },
        ..EngineConfig::default()
    };
    let mut game = audio_sources(&config)
        .into_iter()
        .find_map(|(source, ..)| match source {
            AudioSource::Game(game) => Some(game),
            _ => None,
        })
        .expect("game track");
    let window = |exe_name: &str, has_caption| ForegroundWindow {
        pid: 4242,
        exe_name: exe_name.into(),
        covers_monitor: true,
        has_caption,
        overlay: false,
    };
    assert!(!game.on_foreground(&window("Tools3000.exe", false), |_| true));
    assert!(
        game.on_foreground(&window("DeltaForceClient-Win64-Shipping.exe", true), |_| {
            true
        })
    );
}

#[test]
fn tracks_follow_the_mix_mic_apps_game_order() {
    let mut config = EngineConfig::default();
    config.audio.app_tracks = vec![
        AppTrack {
            exe_name: "Discord.exe".into(),
            label: "Discord".into(),
            enabled: true,
            sync_offset_ms: 0,
        },
        AppTrack {
            exe_name: "chrome.exe".into(),
            label: "Navigateur".into(),
            enabled: false,
            sync_offset_ms: 0,
        },
    ];
    config.audio.desktop_in_full_mix = true;
    config.audio.full_mix_sync_offset_ms = -120;
    let titles: Vec<(String, i32)> = audio_sources(&config)
        .into_iter()
        .map(|(_, title, offset)| (title, offset))
        .collect();
    assert_eq!(
        titles,
        [
            ("Mix complet".to_owned(), -120),
            ("Micro".to_owned(), 0),
            ("Discord".to_owned(), 0),
            ("Jeu".to_owned(), 0),
        ]
    );
}

fn plan(config: &EngineConfig) -> Vec<&'static str> {
    mixdowns(&config.audio, &audio_sources(config))
        .iter()
        .map(|mixdown| match mixdown {
            Mixdown::None => "seule",
            Mixdown::Feed { .. } => "dans la piste 1",
            Mixdown::Mix { buses, .. } if buses.len() == 2 => "somme de 2",
            Mixdown::Mix { .. } => "somme",
        })
        .collect()
}

#[test]
fn the_full_mix_waits_for_the_latest_track_it_adds() {
    let mut config = EngineConfig::default();
    config.audio.microphone_sync_offset_ms = -450;
    config.audio.game_sync_offset_ms = 80;
    let plan = mixdowns(&config.audio, &audio_sources(&config));
    assert!(matches!(plan[0], Mixdown::Mix { lag_ms: 600, .. }));
    config.audio.microphone_in_full_mix = false;
    let plan = mixdowns(&config.audio, &audio_sources(&config));
    assert!(matches!(plan[0], Mixdown::Mix { lag_ms: 200, .. }));
}

#[test]
fn a_game_also_chosen_as_an_app_track_is_added_once() {
    let mut config = EngineConfig::default();
    config.audio.game_exe = Some("FortniteClient-Win64-Shipping.exe".into());
    config.audio.app_tracks = vec![AppTrack {
        exe_name: "fortniteclient-win64-shipping.exe".into(),
        label: "Fortnite".into(),
        enabled: true,
        sync_offset_ms: 0,
    }];
    let sources = audio_sources(&config);
    let plan = mixdowns(&config.audio, &sources);
    let Mixdown::Feed { duplicates, .. } = &plan[3] else {
        panic!("la piste Jeu doit alimenter la piste 1");
    };
    assert!(sources[3].0.is_one_of(duplicates));
    let Mixdown::Feed { duplicates, .. } = &plan[2] else {
        panic!("la piste d'appli doit alimenter la piste 1");
    };
    assert!(!sources[2].0.is_one_of(duplicates));
    config.audio.game_exe = Some("Discord.exe".into());
    let sources = audio_sources(&config);
    let Mixdown::Feed { duplicates, .. } = &mixdowns(&config.audio, &sources)[3] else {
        panic!("la piste Jeu doit alimenter la piste 1");
    };
    assert!(!sources[3].0.is_one_of(duplicates));
}

#[test]
fn the_full_mix_adds_up_the_chosen_tracks_unless_it_takes_the_desktop() {
    let mut config = EngineConfig::default();
    assert!(matches!(
        audio_sources(&config)[0].0,
        AudioSource::TracksMix
    ));
    assert_eq!(
        plan(&config),
        ["somme de 2", "dans la piste 1", "dans la piste 1"]
    );
    config.audio.desktop_in_full_mix = true;
    assert!(matches!(
        audio_sources(&config)[0].0,
        AudioSource::DesktopExceptPalaClips
    ));
    assert_eq!(plan(&config), ["somme", "dans la piste 1", "seule"]);
    config.audio.desktop_excludes_palaclips = false;
    assert!(matches!(
        audio_sources(&config)[0].0,
        AudioSource::SystemMix { .. }
    ));
    assert_eq!(plan(&config), ["somme", "dans la piste 1", "seule"]);
    config.audio.microphone_in_full_mix = false;
    assert_eq!(plan(&config), ["seule", "seule", "seule"]);
}

#[test]
fn a_translated_default_name_renames_the_track_without_restarting() {
    let french = EngineConfig::default();
    let mut english = french.clone();
    english.audio.default_names.mix = "Full mix".into();
    assert!(!needs_restart(&french, &english));
    assert_eq!(track_descriptors(&english)[0].title, "Full mix");
    let mut renamed = french.clone();
    renamed.audio.game_label = Some("Partie".into());
    assert!(!needs_restart(&french, &renamed));
}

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
        time_bases: Vec::new(),
        receivers: Vec::new(),
        alerts: Vec::new(),
        meters: Vec::new(),
        level_interval: None,
        next_levels: Hns::ZERO,
        rings: Vec::new(),
        spool: None,
        game: Arc::new(Mutex::new(current_game(config))),
        _foreground: None,
        next_stats: Hns::ZERO,
        recorder: None,
        pending_record: None,
        record_output: None,
        post_roll: None,
        encoder: String::new(),
        encoders: Vec::new(),
        performance: None,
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
    let given_up = core.recover(EngineError::NoVideoEncoder, &tries, Core::try_arm);
    assert!(given_up.is_err());
    let cut = ["encoder_reset", "ReplayArmed", "Idle"];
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
        Core::try_arm,
    );
    assert!(given_up.is_err());
    let cut = ["encoder_reset", lost[0], lost[1], "Idle"];
    assert_eq!(said(&received), cut);

    let (mut core, received) = running_core(without_its_window());
    core.disarm();
    assert_eq!(said(&received), ["Idle"]);
}

#[test]
fn a_recording_goes_on_after_a_cut_and_leaves_what_ran_before_it() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some(std::env::temp_dir());
    let lost = ["levels []", "0 bytes"];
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
            assert_eq!(heard, ["encoder_reset", lost[0], lost[1]]);
            continue;
        }
        let cut = [
            "encoder_reset",
            lost[0],
            lost[1],
            "ReplayArmed",
            "Recording",
        ];
        assert_eq!(heard, cut);
        core.recording_ended();
        assert_eq!(said(&received), [left]);
    }
}

#[test]
fn a_recording_refused_after_a_cut_leaves_no_replay_that_nobody_started() {
    let mut config = without_its_window();
    config.storage.clips_dir = Some("palaclips-never-there".into());
    for (replay_was_armed, heard) in [
        (false, vec!["recording_failed", "Idle"]),
        (true, vec!["recording_failed"]),
    ] {
        let (mut core, received) = running_core(config.clone());
        core.record_again(replay_was_armed);
        assert_eq!(said(&received), heard);
        assert_eq!(core.pipeline.is_some(), replay_was_armed);
    }
}

#[test]
fn a_calibration_that_loses_its_capture_fails_without_starting_the_replay() {
    for (was_armed, heard) in [
        (false, vec!["Idle"]),
        (true, vec!["Idle", "replay_arm_failed"]),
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
        core.finish_calibration(Ok(()));
        let failed = answer.try_recv().expect("answer");
        assert!(matches!(failed, Err(EngineError::VideoCaptureStopped)));
        assert_eq!(said(&received), heard, "only what ran before is started");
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
    assert_eq!(said(&received), cut);
    assert!(core.pipeline.is_some());

    let (mut core, received) = running_core(without_its_window());
    core.capture_broke(EngineError::VideoCaptureStopped, &tries, Core::try_arm);
    let over = "no more encoder_reset";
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
        core.capture_broke(EngineError::VideoCaptureStopped, &tries, Core::try_arm);
        let cut = [
            "encoder_reset",
            "levels []",
            "0 bytes",
            "ReplayArmed",
            "Idle",
        ];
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
fn a_capture_that_falls_after_every_start_ends_up_stopped() {
    let (mut core, received) = running_core(without_its_window());
    for _ in 0..2 {
        let tries = [Duration::ZERO; 2];
        core.capture_broke(EngineError::VideoCaptureStopped, &tries, start_again);
        assert_eq!(said(&received), ["encoder_reset", "levels []", "0 bytes"]);
    }
    let tries = [Duration::ZERO; 2];
    core.capture_broke(EngineError::VideoCaptureStopped, &tries, start_again);
    let over = ["no more encoder_reset", "replay_stopped", "Idle"];
    assert_eq!(said(&received), over);
    assert!(core.pipeline.is_none());
}

fn core_ending_a_clip() -> (Core, Receiver<EngineEvent>) {
    let (mut core, received) = running_core(without_its_window());
    let pipeline = core.pipeline.as_mut().expect("pipeline");
    pipeline.post_roll = Some(PostRoll {
        recorder: Recorder::without_a_file(),
        cut: PostRollCut::new(Hns::ZERO, Vec::new()),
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

#[test]
fn renamed_tracks_keep_their_order_and_offsets() {
    let mut config = EngineConfig::default();
    config.audio.full_mix_label = Some("Tout".into());
    config.audio.microphone_label = Some("Voix".into());
    config.audio.game_label = Some("Partie".into());
    config.audio.game_sync_offset_ms = 40;
    let titles: Vec<(String, i32)> = audio_sources(&config)
        .into_iter()
        .map(|(_, title, offset)| (title, offset))
        .collect();
    assert_eq!(
        titles,
        [
            ("Tout".to_owned(), 0),
            ("Voix".to_owned(), 0),
            ("Partie".to_owned(), 40),
        ]
    );
}

#[test]
fn capture_label_names_the_window_or_its_fallback_screen() {
    let window = CaptureTarget::Window {
        exe_name: "FortniteClient-Win64-Shipping.exe".into(),
        title_hint: None,
    };
    let direct = capture_label(&window, false);
    assert_eq!(direct.code, "source_window");
    assert_eq!(direct.params["exe"], "FortniteClient-Win64-Shipping.exe");
    assert_eq!(capture_label(&window, true).code, "source_window_fallback");
    assert_eq!(
        capture_label(&CaptureTarget::PrimaryMonitor, false).code,
        "source_primary_screen"
    );
}

#[test]
fn only_capture_or_source_changes_restart_the_replay() {
    let old = EngineConfig::default();
    let mut longer = old.clone();
    longer.replay.duration_secs = 120;
    assert!(!needs_restart(&old, &longer));
    let mut other_fps = old.clone();
    other_fps.video.fps = 120;
    assert!(needs_restart(&old, &other_fps));
    let mut no_mic = old.clone();
    no_mic.audio.record_microphone = false;
    assert!(needs_restart(&old, &no_mic));
    let mut on_disk = old.clone();
    on_disk.replay.storage = ReplayStorage::Disk;
    assert!(needs_restart(&old, &on_disk));
}

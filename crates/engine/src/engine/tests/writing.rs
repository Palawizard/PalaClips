use super::*;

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

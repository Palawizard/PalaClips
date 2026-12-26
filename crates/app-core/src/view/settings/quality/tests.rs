use super::*;

#[test]
fn a_recording_that_stops_following_the_replay_starts_from_it() {
    let mut config = EngineConfig::default();
    config.video.fps = 120;
    follow_the_replay(&mut config, false);
    assert_eq!(config.record.video.map(|video| video.fps), Some(120));
    config.video.fps = 60;
    assert_eq!(config.record_video().fps, 120);
    follow_the_replay(&mut config, true);
    assert_eq!(config.record.video, None);
}

#[test]
fn a_length_is_said_in_minutes_and_seconds() {
    let (config, encoders) = (EngineConfig::default(), Encoders::default());
    let facts = Facts {
        language: Language::Fr,
        config: &config,
        replay: None,
        recording: None,
        encoders: &encoders,
        free_memory: None,
    };
    for (seconds, expected) in [
        (45, "45 s"),
        (60, "1 min"),
        (90, "1 min 30 s"),
        (3600, "60 min"),
    ] {
        assert_eq!(facts.duration(seconds), expected);
    }
}

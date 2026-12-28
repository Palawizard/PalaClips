use palaclips_engine::EngineConfig;
use palaclips_engine::config::{
    AdapterId, AdapterLocation, CaptureTarget, EncoderChoice, RecordVideo, VideoCodec,
};
use palaclips_engine::encode::{AdapterInfo, EncoderInfo};

use crate::testing::{TestApp, capture_of};

fn screen_card() -> AdapterInfo {
    AdapterInfo {
        id: AdapterId {
            vendor: 1,
            device: 2,
            subsystem: 3,
            location: AdapterLocation::Pci([1, 0, 0]),
        },
        name: "Screen".into(),
        is_default: false,
    }
}

#[test]
fn the_active_encoder_is_only_told_for_the_settings_captured() {
    let app = TestApp::new("active-encoder");
    let mut draft = app.core.config();
    assert_eq!(app.core.active_encoder_for(&draft), None);
    draft.record.video = Some(RecordVideo {
        fps: 30,
        ..RecordVideo::from_video(&draft.video)
    });
    let told = |draft: &EngineConfig| app.core.active_encoder_for(draft);
    for captured in [draft.clone(), draft.for_recording()] {
        app.receive(capture_of(captured, &[]));
        assert_eq!(told(&draft), Some(EncoderChoice::Hardware));
        let mut other = draft.clone();
        other.capture = CaptureTarget::Monitor {
            device_name: "other".into(),
            monitor_path: None,
        };
        assert_eq!(told(&other), None);
        other = draft.clone();
        other.video.encoder = EncoderChoice::Cpu;
        assert_eq!(told(&other), None);
    }
    app.receive(capture_of(draft.clone(), &[]));
    draft.record.video = None;
    let kept = app.core.active_encoder_for(&draft);
    assert_eq!(kept, Some(EncoderChoice::Hardware), "the replay goes on");
}

#[test]
fn a_reset_keeps_the_quality_the_card_of_the_screen_can_hold() {
    let card = screen_card();
    let encoder = |adapter: Option<AdapterInfo>, hardware| EncoderInfo {
        adapter,
        name: "h264".into(),
        description: String::new(),
        codec: VideoCodec::H264,
        hardware,
        failure: None,
    };
    let app = TestApp::new("reset-screen-card");
    app.use_encoders(vec![
        encoder(Some(card.clone()), true),
        encoder(None, false),
    ]);
    let lowered = || {
        let mut config = EngineConfig::default();
        app.core.lower_for_the_processor(&mut config);
        config.video.fps < EngineConfig::default().video.fps
    };
    assert!(lowered(), "only the processor is left");
    app.shell.show_the_screen_with(Some(card));
    assert!(!lowered());
}

#[test]
fn only_the_automatic_mode_tries_the_card_of_the_screen() {
    let app = TestApp::new("card-tried-first");
    app.shell.show_the_screen_with(Some(screen_card()));
    let mut config = app.core.config();
    for (encoder, tried) in [
        (EncoderChoice::Auto, true),
        (EncoderChoice::Hardware, false),
        (EncoderChoice::Cpu, false),
    ] {
        config.video.encoder = encoder;
        let card = app.core.card_tried_first(&config);
        assert_eq!(card.is_some(), tried, "{encoder:?}");
    }
}

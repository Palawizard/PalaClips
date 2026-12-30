use palaclips_engine::config::{AdapterId, AdapterLocation};
use palaclips_engine::encode::AdapterInfo;

use super::*;
use crate::i18n::phrase;

const SOURCE: u32 = 1440;

fn encoder(codec: VideoCodec, hardware: bool, works: bool) -> EncoderInfo {
    EncoderInfo {
        adapter: None,
        name: format!("{codec:?}-{hardware}"),
        description: String::new(),
        codec,
        hardware,
        failure: (!works).then(|| "refused".into()),
    }
}

fn card(bus: u32, is_default: bool) -> AdapterInfo {
    AdapterInfo {
        id: AdapterId {
            vendor: 0x10DE,
            device: 1,
            subsystem: 0,
            location: AdapterLocation::Pci([bus, 0, 0]),
        },
        name: "Same model".into(),
        is_default,
    }
}

fn of_card(card: &AdapterInfo, codec: VideoCodec) -> EncoderInfo {
    EncoderInfo {
        adapter: Some(card.clone()),
        name: format!("{codec:?}_nvenc"),
        ..encoder(codec, true, true)
    }
}

fn known(graphics: &[VideoCodec]) -> Encoders {
    let mut list = vec![
        encoder(VideoCodec::H264, false, true),
        encoder(VideoCodec::Av1, false, true),
    ];
    list.extend(CODECS.map(|codec| encoder(codec, true, graphics.contains(&codec))));
    let mut encoders = Encoders::default();
    encoders.answered(Ok(list));
    encoders
}

fn config(fps: u32, resolution: OutputResolution, codec: VideoCodec) -> EngineConfig {
    let mut config = EngineConfig::default();
    config.video.fps = fps;
    config.video.resolution = resolution;
    config.video.codec = codec;
    config
}

fn disabled<T: Copy>(offers: &[Offer<T>]) -> Vec<bool> {
    offers.iter().map(|offer| offer.disabled).collect()
}

#[test]
fn automatic_prefers_the_output_only_when_it_can_handle_both_codecs() {
    let default = card(1, true);
    let output = card(2, false);
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        of_card(&default, VideoCodec::H264),
        of_card(&default, VideoCodec::Av1),
        of_card(&output, VideoCodec::H264),
    ]));
    let mut settings = config(60, OutputResolution::Native, VideoCodec::H264);
    assert_eq!(encoders.selected(&settings), EncoderChoice::Hardware);
    encoders.set_output(&CaptureTarget::PrimaryMonitor, Some(output.clone()));
    assert_eq!(
        encoders.selected(&settings),
        EncoderChoice::Device(output.id)
    );
    assert_eq!(settings.video.encoder, EncoderChoice::Auto);
    assert_eq!(encoders.capture_card(EncoderChoice::Cpu), Some(&default));
    settings.record.video = Some(RecordVideo {
        codec: VideoCodec::Av1,
        ..RecordVideo::from_video(&settings.video)
    });
    assert_eq!(encoders.selected(&settings), EncoderChoice::Hardware);
    settings.video.encoder = EncoderChoice::Device(output.id);
    assert_eq!(encoders.selected(&settings), settings.video.encoder);
    encoders.set_output(&CaptureTarget::PrimaryMonitor, None);
    assert_eq!(encoders.selected(&settings), settings.video.encoder);
}

fn on_two_cards(target: &CaptureTarget) -> Encoders {
    let (default, output) = (card(1, true), card(2, false));
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        of_card(&default, VideoCodec::H264),
        of_card(&default, VideoCodec::Hevc),
        of_card(&output, VideoCodec::H264),
        of_card(&output, VideoCodec::Av1),
    ]));
    encoders.set_output(target, Some(output));
    encoders
}

fn offered(encoders: &Encoders, other: Option<Beside>) -> Vec<VideoCodec> {
    let codecs = encoders.codecs(Language::En, EncoderChoice::Auto, other);
    let offered = codecs.into_iter().filter(|codec| !codec.disabled);
    offered.map(|codec| codec.value).collect()
}

#[test]
fn automatic_only_offers_codecs_one_card_can_make_together() {
    let encoders = on_two_cards(&CaptureTarget::PrimaryMonitor);
    let sorted = |codecs: &[VideoCodec]| -> Vec<_> {
        CODECS.into_iter().filter(|c| codecs.contains(c)).collect()
    };
    assert_eq!(offered(&encoders, None), CODECS);
    for (other, together) in [
        (Some(VideoCodec::H264), &CODECS[..]),
        (
            Some(VideoCodec::Hevc),
            &[VideoCodec::H264, VideoCodec::Hevc],
        ),
        (Some(VideoCodec::Av1), &[VideoCodec::H264, VideoCodec::Av1]),
    ] {
        for beside in [Beside::Replay, Beside::Recording] {
            let other = other.map(beside);
            assert_eq!(offered(&encoders, other), sorted(together), "{other:?}");
        }
    }
    let help = |other| {
        let auto = EncoderChoice::Auto;
        encoders.codec_help(Language::En, auto, VideoCodec::H264, other)
    };
    assert_eq!(help(None), None);
    let apart = help(Some(Beside::Recording(VideoCodec::Hevc))).expect("AV1 is on the other card");
    assert!(
        apart.contains("same graphics card") && apart.contains("AV1"),
        "{apart}"
    );
}

#[test]
fn the_card_of_the_screen_is_only_left_for_one_that_makes_both_videos() {
    use palaclips_engine::config::RecordVideo;
    let (default, output) = (card(1, true), card(2, false));
    let mut config = EngineConfig::default();
    config.video.codec = VideoCodec::Hevc;
    config.record.video = Some(RecordVideo {
        codec: VideoCodec::H264,
        ..RecordVideo::from_video(&config.video)
    });
    let on_the_screen = EncoderChoice::Device(output.id);
    for (on_default, expected) in [
        (vec![VideoCodec::H264], on_the_screen),
        (
            vec![VideoCodec::H264, VideoCodec::Hevc],
            EncoderChoice::Hardware,
        ),
    ] {
        let mut encoders = Encoders::default();
        let on_default = on_default.into_iter().map(|codec| of_card(&default, codec));
        let on_output = [of_card(&output, VideoCodec::Hevc)];
        encoders.answered(Ok(on_default.chain(on_output).collect()));
        encoders.set_output(&CaptureTarget::PrimaryMonitor, Some(output.clone()));
        assert_eq!(encoders.selected(&config), expected);
    }
}

#[test]
fn a_codec_no_card_has_does_not_take_the_others_away() {
    let (default, output) = (card(1, true), card(2, false));
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        of_card(&default, VideoCodec::H264),
        of_card(&default, VideoCodec::Hevc),
        of_card(&output, VideoCodec::H264),
    ]));
    encoders.set_output(&CaptureTarget::PrimaryMonitor, Some(output));
    let working = [VideoCodec::H264, VideoCodec::Hevc];
    let nowhere = Some(Beside::Recording(VideoCodec::Av1));
    assert_eq!(offered(&encoders, nowhere), working);
}

#[test]
fn a_codec_missing_everywhere_is_not_told_as_one_of_another_card() {
    let (default, output) = (card(1, true), card(2, false));
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        of_card(&default, VideoCodec::H264),
        of_card(&output, VideoCodec::Hevc),
    ]));
    encoders.set_output(&CaptureTarget::PrimaryMonitor, Some(output));
    let (auto, h264) = (EncoderChoice::Auto, VideoCodec::H264);
    let told = encoders.codec_help(Language::Fr, auto, h264, Some(Beside::Recording(h264)));
    let said = |key, codec: &str| phrase(Language::Fr, key, &[("codecs", codec.into())]);
    let nowhere = said("settings.replay.codecUnavailable", "AV1");
    let apart = said("settings.replay.codecOnAnotherCard", "HEVC");
    assert_eq!(told, Some(format!("{nowhere} {apart}")));
}

#[test]
fn a_window_keeps_its_codecs_and_its_card_from_one_screen_to_another() {
    let window = CaptureTarget::Window {
        exe_name: "game.exe".into(),
        title_hint: None,
    };
    let mut encoders = on_two_cards(&window);
    let settings = |codec| config(60, OutputResolution::Native, codec);
    let other = EncoderChoice::Device(card(2, false).id);
    for (screen, h264) in [
        (Some(card(2, false)), other),
        (Some(card(1, true)), EncoderChoice::Hardware),
        (None, EncoderChoice::Hardware),
    ] {
        encoders.set_output(&window, screen);
        assert_eq!(offered(&encoders, None), CODECS);
        assert_eq!(encoders.selected(&settings(VideoCodec::Av1)), other);
        assert_eq!(encoders.selected(&settings(VideoCodec::H264)), h264);
    }
}

#[test]
fn a_codec_of_the_other_card_keeps_the_recording_that_card_makes() {
    let (h264, hevc, av1) = (VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1);
    let screen = CaptureTarget::PrimaryMonitor;
    let mut encoders = on_two_cards(&screen);
    for output in [Some(card(1, true)), None] {
        encoders.set_output(&screen, output);
        let sorted = |other| {
            let mut offered = offered(&encoders, Some(other));
            offered.sort_by_key(|codec| [h264, hevc, av1].iter().position(|c| c == codec));
            offered
        };
        assert_eq!(sorted(Beside::Replay(av1)), [h264, av1]);
        assert_eq!(sorted(Beside::Recording(h264)), [h264, hevc, av1]);
        assert_eq!(sorted(Beside::Recording(av1)), [av1]);
        assert_eq!(sorted(Beside::Replay(h264)), [h264, hevc]);
        let mut settings = config(60, OutputResolution::Native, av1);
        settings.record.video = Some(RecordVideo {
            codec: h264,
            ..RecordVideo::from_video(&settings.video)
        });
        settings.video.encoder = EncoderChoice::Device(card(2, false).id);
        encoders.choose(&mut settings, EncoderChoice::Auto, SOURCE);
        assert_eq!(
            (settings.video.codec, settings.record_video().codec),
            (av1, h264)
        );
    }
}

#[test]
fn the_screen_card_comes_before_another_one_that_has_the_codec_too() {
    let (h264, hevc, av1) = (VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1);
    let (default, other, screen) = (card(1, true), card(2, false), card(3, false));
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        of_card(&default, h264),
        of_card(&other, hevc),
        of_card(&other, av1),
        of_card(&screen, h264),
        of_card(&screen, hevc),
    ]));
    encoders.set_output(&CaptureTarget::PrimaryMonitor, Some(screen.clone()));
    let beside = |codec| offered(&encoders, Some(Beside::Replay(codec)));
    assert!(
        !beside(hevc).contains(&av1),
        "the card of the screen makes the replay"
    );
    assert!(beside(av1).contains(&hevc) && !beside(av1).contains(&h264));
    let settings = config(60, OutputResolution::Native, hevc);
    assert_eq!(
        encoders.selected(&settings),
        EncoderChoice::Device(screen.id)
    );
}

#[test]
fn going_back_to_automatic_keeps_both_videos_on_one_card() {
    let mut encoders = on_two_cards(&CaptureTarget::PrimaryMonitor);
    let mut settings = config(60, OutputResolution::Native, VideoCodec::Hevc);
    settings.record.video = Some(RecordVideo {
        codec: VideoCodec::Av1,
        ..RecordVideo::from_video(&settings.video)
    });
    settings.video.encoder = EncoderChoice::Cpu;
    encoders.choose(&mut settings, EncoderChoice::Auto, SOURCE);
    assert_eq!(settings.video.encoder, EncoderChoice::Auto);
    assert_eq!(settings.video.codec, VideoCodec::Hevc);
    assert_eq!(settings.record_video().codec, VideoCodec::H264);
}

#[test]
fn the_card_of_the_screen_is_kept_until_the_target_changes() {
    let screen = CaptureTarget::PrimaryMonitor;
    let mut encoders = Encoders::default();
    let name = |encoders: &Encoders| encoders.output_name(Language::En);
    assert_eq!(name(&encoders), UNKNOWN);
    encoders.set_output(&screen, None);
    assert_eq!(name(&encoders), "Unknown");
    encoders.set_output(&screen, Some(card(2, false)));
    encoders.look_at(&screen);
    assert_eq!(name(&encoders), "Same model");
    encoders.look_at(&CaptureTarget::Monitor {
        device_name: "other".into(),
        monitor_path: None,
    });
    assert_eq!(name(&encoders), UNKNOWN);
}

#[test]
fn an_automatic_choice_becomes_the_processor_only_once_the_list_is_read() {
    let settings = config(60, OutputResolution::Native, VideoCodec::H264);
    assert_eq!(Encoders::default().selected(&settings), EncoderChoice::Auto);
    assert_eq!(known(&[]).selected(&settings), EncoderChoice::Cpu);
}

fn help(encoders: &Encoders, choice: EncoderChoice) -> Option<(String, bool)> {
    let help = encoders.help(Language::Fr, choice);
    help.map(|help| (help.text, help.warns))
}

fn said(key: &str, warns: bool) -> Option<(String, bool)> {
    Some((text(Language::Fr, key), warns))
}

#[test]
fn nothing_is_missing_nor_lowered_while_the_encoders_are_unknown() {
    let mut encoders = Encoders::default();
    let fast = config(144, OutputResolution::Native, VideoCodec::Hevc);
    for refused in [false, true] {
        if refused {
            encoders.answered(Err(Localized::new("internal_error")));
        }
        assert_eq!(
            disabled(&encoders.choices(Language::Fr, EncoderChoice::Auto)),
            [false; 3]
        );
        let codecs = encoders.codecs(Language::Fr, EncoderChoice::Auto, None);
        assert_eq!(disabled(&codecs), [false; 3]);
        let mut chosen = fast.clone();
        chosen.video.encoder = EncoderChoice::Hardware;
        encoders.choose(&mut chosen, EncoderChoice::Auto, SOURCE);
        assert_eq!(chosen, fast);
        assert_eq!(encoders.processor_codec_of(&chosen), None);
        let expected = refused.then(|| {
            let error = Localized::new("internal_error");
            (message(Language::Fr, &error), true)
        });
        assert_eq!(help(&encoders, EncoderChoice::Auto), expected);
    }
}

#[test]
fn the_processor_gets_a_video_it_can_follow_and_the_card_gets_its_own_back() {
    let mut encoders = known(&CODECS);
    let mut config = config(144, OutputResolution::Native, VideoCodec::Hevc);
    let own = RecordVideo {
        resolution: OutputResolution::Height { height: 720 },
        codec: VideoCodec::Av1,
        fps: 60,
        ..RecordVideo::from_video(&config.video)
    };
    config.record.video = Some(own);
    let before = config.clone();
    encoders.choose(&mut config, EncoderChoice::Cpu, SOURCE);
    let video = QualityTab::Replay.video(&config);
    assert_eq!((video.fps, video.codec), (30, VideoCodec::H264));
    assert_eq!(video.resolution, OutputResolution::Height { height: 1080 });
    let lowered = RecordVideo { fps: 30, ..own };
    assert_eq!(config.record.video, Some(lowered));
    config.video.quality = palaclips_engine::config::VideoQuality::Light;
    encoders.choose(&mut config, EncoderChoice::Auto, SOURCE);
    assert_eq!(config.record.video, before.record.video);
    assert_eq!(config.video.fps, 144);
    assert_eq!(config.video.resolution, OutputResolution::Native);
    assert_eq!(config.video.codec, VideoCodec::Hevc);
    assert_ne!(config.video.quality, before.video.quality);
}

#[test]
fn only_the_processor_has_its_video_lowered() {
    let heavy = || config(60, OutputResolution::Native, VideoCodec::H264);
    let lowered = |encoders: &Encoders, mut config: EngineConfig| {
        encoders.lower_for_the_processor(&mut config, SOURCE);
        config
    };
    assert_eq!(lowered(&Encoders::default(), heavy()), heavy());
    assert_eq!(lowered(&known(&[VideoCodec::H264]), heavy()), heavy());
    let light = lowered(&known(&[]), heavy());
    assert_eq!(light.video.fps, 30);
    let height = OutputResolution::Height { height: 1080 };
    assert_eq!(light.video.resolution, height);
    assert_eq!(lowered(&known(&[]), light.clone()), light);
    let mut none_works = Encoders::default();
    none_works.answered(Ok(vec![encoder(VideoCodec::H264, false, false)]));
    assert_eq!(lowered(&none_works, heavy()), heavy());
}

#[test]
fn restoring_quality_on_a_software_only_pc_preserves_the_hardware_page_codec() {
    let saved = config(60, OutputResolution::Native, VideoCodec::Hevc);
    for source in [None, Some(SOURCE)] {
        let mut defaults = crate::view::settings::defaults::restored(
            crate::view::destination::Section::Replay,
            &saved,
        );
        known(&[]).lower_the_defaults(&mut defaults, &saved, source);
        assert_eq!(defaults.video.fps, CPU_FPS);
        assert_eq!(defaults.video.codec, VideoCodec::Hevc);
        assert_eq!(defaults.video.encoder, saved.video.encoder);
    }
}

#[test]
fn leaving_a_card_for_the_processor_lowers_what_it_cannot_follow() {
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        of_card(&card(2, false), VideoCodec::Hevc),
        encoder(VideoCodec::H264, false, true),
    ]));
    let mut saved = config(144, OutputResolution::Native, VideoCodec::Hevc);
    saved.video.encoder = EncoderChoice::Device(card(2, false).id);
    let lowered = encoders.restore(&saved, SOURCE);
    assert_eq!(lowered.video.encoder, EncoderChoice::Auto);
    assert_eq!(
        (lowered.video.fps, lowered.video.codec),
        (30, VideoCodec::H264)
    );
    let height = OutputResolution::Height { height: 1080 };
    assert_eq!(lowered.video.resolution, height);
    assert_eq!(encoders.restored(&lowered, SOURCE), lowered);
    let mut fast = lowered.clone();
    fast.video.fps = 60;
    let untouched = encoders.restored(&fast, SOURCE);
    assert_eq!(untouched, fast, "already on the processor");
    let mut back = lowered;
    encoders.choose(&mut back, saved.video.encoder, SOURCE);
    assert_eq!(back, saved);
}

#[test]
fn going_back_to_the_usual_encoder_gives_the_quality_back() {
    let mut encoders = known(&CODECS);
    let before = config(144, OutputResolution::Native, VideoCodec::H264);
    let mut config = before.clone();
    encoders.choose(&mut config, EncoderChoice::Cpu, SOURCE);
    assert_eq!(config.video.fps, 30);
    assert_eq!(encoders.restored(&config, SOURCE), before);
}

#[test]
fn two_cards_of_the_same_model_have_their_own_names() {
    let mut encoders = Encoders::default();
    let (first, second) = (card(1, true), card(2, false));
    encoders.answered(Ok(vec![
        of_card(&first, VideoCodec::H264),
        of_card(&first, VideoCodec::Hevc),
        of_card(&second, VideoCodec::H264),
        encoder(VideoCodec::H264, false, true),
    ]));
    let choices = encoders.choices(Language::Fr, EncoderChoice::Auto);
    let cards: Vec<_> = choices[1..3].iter().map(|o| (o.value, &*o.text)).collect();
    let expected = [
        (EncoderChoice::Device(first.id), "NVENC · Same model #1"),
        (EncoderChoice::Device(second.id), "NVENC · Same model #2"),
    ];
    assert_eq!(cards, expected);
    assert_eq!(choices.len(), 4);
}

#[test]
fn the_former_choice_of_the_card_stays_shown_until_it_is_replaced() {
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![of_card(&card(1, true), VideoCodec::H264)]));
    let offers = |current| {
        let choices = encoders.choices(Language::Fr, current);
        choices
            .iter()
            .any(|offer| offer.value == EncoderChoice::Hardware)
    };
    assert!(offers(EncoderChoice::Hardware));
    assert!(!offers(EncoderChoice::Auto));
}

#[test]
fn encoders_that_could_not_be_read_are_not_said_to_be_tested_for_ever() {
    let saved = EncoderChoice::Device(card(2, false).id);
    let mut encoders = Encoders::default();
    let name = |encoders: &Encoders| encoders.processor_name(Language::Fr, saved);
    assert_eq!(
        name(&encoders),
        text(Language::Fr, "settings.hardware.checking")
    );
    encoders.answered(Err(Localized::new("internal_error")));
    assert_eq!(
        name(&encoders),
        text(Language::Fr, "settings.hardware.unknown")
    );
}

#[test]
fn defaults_keep_the_size_that_was_chosen_while_the_source_is_not_measured() {
    let native = config(30, OutputResolution::Native, VideoCodec::H264);
    let small = OutputResolution::Height { height: 1080 };
    let restored = |source| {
        let mut defaults = config(60, OutputResolution::Native, VideoCodec::H264);
        known(&[]).lower_the_defaults(&mut defaults, &native, source);
        (defaults.video.fps, defaults.video.resolution)
    };
    assert_eq!(restored(None), (30, OutputResolution::Native));
    assert_eq!(restored(Some(1080)), (30, OutputResolution::Native));
    assert_eq!(restored(Some(SOURCE)), (30, small));
    let graphics = known(&[VideoCodec::H264]);
    let mut defaults = config(60, OutputResolution::Native, VideoCodec::H264);
    let chosen = config(30, small, VideoCodec::H264);
    graphics.lower_the_defaults(&mut defaults, &chosen, None);
    assert_eq!(defaults.video.resolution, OutputResolution::Native);
}

#[test]
fn a_recording_that_follows_the_replay_still_follows_it_on_the_processor() {
    let mut encoders = known(&CODECS);
    let mut config = config(60, OutputResolution::Native, VideoCodec::H264);
    encoders.choose(&mut config, EncoderChoice::Cpu, 1080);
    assert_eq!(config.record.video, None);
    assert_eq!(config.video.resolution, OutputResolution::Native);
}

#[test]
fn what_was_lowered_is_forgotten_with_the_page() {
    let mut encoders = known(&CODECS);
    let mut config = config(144, OutputResolution::Native, VideoCodec::H264);
    encoders.choose(&mut config, EncoderChoice::Cpu, SOURCE);
    encoders.forget_what_was_lowered();
    encoders.choose(&mut config, EncoderChoice::Hardware, SOURCE);
    assert_eq!(config.video.fps, 30);
}

#[test]
fn a_missing_saved_adapter_stays_visible_and_cannot_offer_another_cards_codecs() {
    let saved = EncoderChoice::Device(AdapterId {
        vendor: 0x1002,
        device: 5,
        subsystem: 0,
        location: AdapterLocation::Pci([2, 0, 0]),
    });
    let encoders = known(&CODECS);
    let choices = encoders.choices(Language::ZhCn, saved);
    assert!(choices.iter().any(|row| row.value == saved && row.disabled));
    assert!(encoders.capabilities(saved).is_empty());
    assert_eq!(
        disabled(&encoders.codecs(Language::ZhCn, saved, None)),
        [true; 3]
    );
    assert!(encoders.help(Language::ZhCn, saved).expect("missing").warns);
}

#[test]
fn a_computer_without_a_working_card_says_it_and_only_offers_its_processor() {
    let encoders = known(&[]);
    let choices = encoders.choices(Language::Fr, EncoderChoice::Auto);
    assert_eq!(disabled(&choices), [false, true, false]);
    let codecs = encoders.codecs(Language::Fr, EncoderChoice::Auto, None);
    assert_eq!(disabled(&codecs), [false, true, false]);
    let expected = said("settings.replay.encoderCpuNoGpu", true);
    assert_eq!(help(&encoders, EncoderChoice::Auto), expected);
    let hevc = config(30, OutputResolution::Native, VideoCodec::Hevc);
    let used = encoders.processor_codec_of(&hevc);
    assert_eq!(used, Some(VideoCodec::H264));
}

#[test]
fn the_help_names_the_chip_that_encodes() {
    let encoders = known(&[VideoCodec::H264]);
    let expected = said("settings.replay.encoderGpu", false);
    assert_eq!(help(&encoders, EncoderChoice::Auto), expected);
    assert_eq!(help(&encoders, EncoderChoice::Hardware), None);
    let expected = said("settings.replay.encoderCpu", true);
    assert_eq!(help(&encoders, EncoderChoice::Cpu), expected);
}

#[test]
fn the_codecs_that_are_missing_are_named() {
    let codec_help =
        |encoders: &Encoders, choice, codec| encoders.codec_help(Language::En, choice, codec, None);
    let some = known(&[VideoCodec::H264]);
    let on_the_card = codec_help(&some, EncoderChoice::Hardware, VideoCodec::H264);
    let expected = "Not available on this graphics card: HEVC, AV1.";
    assert_eq!(on_the_card.as_deref(), Some(expected));
    let on_the_processor = codec_help(&some, EncoderChoice::Cpu, VideoCodec::Av1);
    let expected = "Not available on the processor: HEVC.";
    assert_eq!(on_the_processor.as_deref(), Some(expected));
    let replaced = codec_help(&some, EncoderChoice::Cpu, VideoCodec::Hevc);
    let expected = "HEVC isn't available on the processor: H.264 is used instead.";
    assert_eq!(replaced.as_deref(), Some(expected));
    let every = known(&CODECS);
    let nothing = codec_help(&every, EncoderChoice::Auto, VideoCodec::H264);
    assert_eq!(nothing, None);
}

#[test]
fn the_usual_encoder_never_comes_with_a_codec_it_does_not_have() {
    let mut encoders = Encoders::default();
    encoders.answered(Ok(vec![
        encoder(VideoCodec::Av1, false, true),
        encoder(VideoCodec::H264, true, false),
    ]));
    let mut saved = config(60, OutputResolution::Native, VideoCodec::H264);
    saved.video.encoder = EncoderChoice::Hardware;
    let restored = encoders.restored(&saved, SOURCE);
    assert_eq!(restored.video.encoder, EncoderChoice::Auto);
    assert_eq!(restored.video.codec, VideoCodec::Av1);
    assert_eq!(encoders.restored(&restored, SOURCE), restored);
}

#[test]
fn the_usual_encoder_is_still_the_one_of_new_settings() {
    assert_eq!(EngineConfig::default().video.encoder, USUAL);
}

#[test]
fn a_quality_raised_on_the_processor_stays_when_it_keeps_making_the_video() {
    let mut encoders = known(&[]);
    let mut raised = config(60, OutputResolution::Native, VideoCodec::H264);
    raised.video.encoder = EncoderChoice::Cpu;
    let mut usual = raised.clone();
    usual.video.encoder = EncoderChoice::Auto;
    assert_eq!(encoders.restored(&raised, SOURCE), usual);
    encoders.choose(&mut raised, EncoderChoice::Auto, SOURCE);
    assert_eq!(raised, usual);
}

use std::sync::atomic::Ordering;

use palaclips_engine::config::{
    AdapterId, AdapterLocation, EncoderChoice, OutputResolution, RecordVideo, VideoCodec,
};
use palaclips_engine::encode::{EncoderInfo, FormatCapability};
use slint::platform::Key;

use super::quality::{COMBOBOX, encoder, value};
use super::*;
use crate::ui::QualitySettings;

// The model alone would not show an empty cell.
fn assert_format_table(opened: &Opened, rows: &[[&str; 5]]) {
    use crate::testing::{WIDTH, inside, is_whole};

    let pixels = opened.screen.after(1000);
    let headings = [
        "支持的编码格式",
        "编码器",
        "色度采样",
        "位深",
        "宽 × 高上限",
    ];
    let mut cells = opened
        .items(AccessibleRole::Text)
        .into_iter()
        .skip_while(|item| label(item) != headings[0]);
    for expected in std::iter::once(&headings).chain(rows).flatten() {
        let cell = cells.next().expect("missing format table cell");
        assert_eq!(label(&cell), *expected);
        assert!(is_whole(opened.window(), &cell), "{expected} clipped");
        let (left, top) = inside(&cell, 0.0, 0.0);
        let (right, bottom) = inside(&cell, 1.0, 1.0);
        let mut region = (top.ceil() as usize..bottom as usize).flat_map(|y| {
            let start = y * WIDTH as usize;
            &pixels[start + left.ceil() as usize..start + right as usize]
        });
        let background = region.next().expect("empty cell bounds");
        assert!(region.any(|pixel| pixel != background), "{expected} blank");
    }
    let note = cells.next().expect("test conditions after the last row");
    assert!(label(&note).contains("整帧"));
}

fn install_test_encoders(app: &TestApp, opened: &Opened) -> (AdapterId, AdapterId) {
    use palaclips_engine::encode::AdapterInfo;

    let card = |device, name: &str| AdapterInfo {
        id: AdapterId {
            vendor: 0x8086,
            device,
            subsystem: 0,
            location: AdapterLocation::Pci([device, 0, 0]),
        },
        name: name.into(),
        is_default: device == 1,
    };
    let discrete = card(1, "Discrete");
    let integrated = card(2, "Integrated");
    let entry = |card: &AdapterInfo, codec, name: &str| EncoderInfo {
        adapter: Some(card.clone()),
        name: name.into(),
        ..encoder(codec, true)
    };
    let adapters = vec![
        entry(&discrete, VideoCodec::H264, "h264_nvenc"),
        entry(&integrated, VideoCodec::H264, "h264_qsv"),
        entry(&integrated, VideoCodec::Hevc, "hevc_qsv"),
        EncoderInfo {
            name: "h264_mf".into(),
            ..encoder(VideoCodec::H264, false)
        },
        EncoderInfo {
            name: "libsvtav1".into(),
            ..encoder(VideoCodec::Av1, false)
        },
    ];
    let format = |chroma: &str, depth, width, height, full_frame| FormatCapability {
        chroma: chroma.into(),
        depth,
        width: Some(width),
        height: Some(height),
        full_frame,
    };
    let quality = opened.page.settings().quality();
    app.use_encoders(adapters.clone());
    quality.set_formats(&adapters[0], vec![format("4:2:0", 8, 4096, 4096, true)]);
    quality.set_formats(&adapters[1], vec![format("4:2:0", 8, 4096, 2160, true)]);
    quality.set_formats(
        &adapters[2],
        vec![
            format("4:2:0", 10, 8192, 4352, true),
            format("4:4:4", 10, 8192, 5460, false),
        ],
    );
    quality.set_formats(&adapters[3], vec![format("4:2:0", 8, 8192, 8192, false)]);
    quality.set_formats(&adapters[4], vec![format("4:2:0", 10, 16384, 8704, false)]);
    quality.encoders_read(Ok(adapters));
    opened.settle();
    (discrete.id, integrated.id)
}

#[test]
fn hardware_shows_the_display_capture_and_encoder_and_warns_only_across_cards() {
    let app = TestApp::with_engine("hardware-output");
    let opened = Opened::on_settings(&app, Section::Hardware);
    opened.believe_armed();
    let (_, integrated) = install_test_encoders(&app, &opened);
    let encoders = app.core.encoders().expect("encoders");
    let output = encoders
        .iter()
        .filter_map(|e| e.adapter.as_ref())
        .find(|card| card.id == integrated)
        .expect("integrated")
        .clone();
    let shown = QualitySettings::get(opened.page.ui());
    let quality = opened.page.settings().quality();
    quality.set_test_output(Some(output.clone()));
    assert_eq!(shown.get_output_device(), "Integrated");
    assert_eq!(shown.get_capture_device(), "Integrated");
    assert_eq!(shown.get_device(), "Integrated");
    assert!(!shown.get_cross_adapter());
    opened.pick("Encodeur", "NVENC · Discrete");
    opened.work_done();
    quality.set_test_output(Some(output.clone()));
    assert_eq!(shown.get_capture_device(), "Discrete");
    assert!(shown.get_cross_adapter());
    opened.item(AccessibleRole::Text, "L'affichage et la capture");
    opened.resize(900, 600);
    opened.assert_every_language_fits(&app);
    opened.pick("Encodeur", "Logiciel · CPU");
    opened.work_done();
    quality.set_test_output(Some(output));
    assert_eq!(shown.get_device(), "CPU");
    assert_eq!(shown.get_capture_device(), "Discrete");
    assert!(shown.get_cross_adapter());
    quality.set_test_output(None);
    assert!(!shown.get_cross_adapter());
}

#[test]
fn the_capture_badge_follows_the_window_without_a_resize_or_an_encoder_restart() {
    let app = TestApp::with_engine("hardware-window-moved");
    let opened = Opened::on_settings(&app, Section::Hardware);
    let (discrete, integrated) = install_test_encoders(&app, &opened);
    let show = |captured: Option<usize>, selected| {
        app.shell
            .show_displays(two_screens(&app, [integrated, discrete], captured));
        app.shell.show_the_screen_with(card_of(&app, selected));
        opened.screen.pass(1100);
        opened.work_done();
    };
    let ui = QualitySettings::get(opened.page.ui());
    let marked = || {
        let rows = ui.get_screens();
        assert_eq!(rows.row_count(), 2);
        rows.iter().position(|row| row.capturing)
    };
    show(Some(0), discrete);
    assert_eq!(marked(), None, "nothing is captured yet");
    let mut event = palaclips_app_core::testing::capture_of(app.core.config(), &[]);
    if let EngineEvent::CaptureStarted { active_encoder, .. } = &mut event {
        *active_encoder = EncoderChoice::Device(discrete);
    }
    app.receive(event);
    opened.believe_armed();
    show(Some(1), discrete);
    assert_eq!(marked(), Some(1));
    opened.item(AccessibleRole::Text, "Desk : Discrete, En capture");
    assert!(!ui.get_cross_adapter() && !ui.get_recheck_output());
    show(Some(0), integrated);
    assert_eq!(marked(), Some(0));
    opened.item(AccessibleRole::Text, "Panel : Integrated, En capture");
    assert_eq!(ui.get_capture_device(), "Discrete");
    assert!(ui.get_cross_adapter() && ui.get_recheck_output());
    opened.resize(900, 600);
    opened.assert_every_language_fits(&app);
    opened.receive(crate::testing::state_changed(EngineState::Idle));
    assert_eq!(marked(), None);
    assert!(!ui.get_cross_adapter());
    assert_eq!(ui.get_capture_device(), "Integrated");
}

fn card_of(app: &TestApp, id: AdapterId) -> Option<palaclips_engine::encode::AdapterInfo> {
    let encoders = app.core.encoders().expect("encoders");
    let mut cards = encoders.iter().filter_map(|e| e.adapter.as_ref());
    cards.find(|card| card.id == id).cloned()
}

fn two_screens(
    app: &TestApp,
    cards: [AdapterId; 2],
    captured: Option<usize>,
) -> Vec<palaclips_engine::capture::DisplayOutput> {
    let screens = ["Panel", "Desk"].into_iter().zip(cards).enumerate();
    screens
        .map(
            |(index, (name, card))| palaclips_engine::capture::DisplayOutput {
                name: name.into(),
                card: card_of(app, card),
                capturing: captured == Some(index),
            },
        )
        .collect()
}

#[test]
fn the_screens_are_only_read_while_the_section_is_seen() {
    let app = TestApp::with_engine("hardware-screens-read");
    let opened = Opened::on_settings(&app, Section::Hardware);
    let read = || {
        opened.work_done();
        app.shell.screens_read();
        opened.screen.pass(2200);
        opened.work_done();
        !app.shell.screens_read().is_empty()
    };
    assert!(read());
    opened.page.settings().set_rate(LevelRate::Off);
    assert!(!read(), "the window is minimized");
    opened.page.settings().set_rate(LevelRate::Background);
    assert!(read());
    opened.choose_section(Section::Games);
    assert!(!read());
    opened.page.settings().set_rate(LevelRate::Focused);
    assert!(!read(), "another section is shown");
    opened.choose_section(Section::Hardware);
    assert!(read());
    opened.page.settings().hide();
    assert!(!read());
}

#[test]
fn the_card_of_the_screen_is_read_from_the_replay_page_on_and_never_blinks() {
    let app = TestApp::with_engine("hardware-screen-read");
    let card = palaclips_engine::encode::AdapterInfo {
        id: AdapterId {
            vendor: 1,
            device: 2,
            subsystem: 0,
            location: AdapterLocation::Pci([2, 0, 0]),
        },
        name: "Screen card".into(),
        is_default: false,
    };
    app.shell.show_the_screen_with(Some(card.clone()));
    let opened = Opened::on_settings(&app, Section::Replay);
    opened.work_done();
    let output = || QualitySettings::get(opened.page.ui()).get_output_device();
    opened.choose_section(Section::Hardware);
    opened.settle();
    assert_eq!(
        output(),
        "Screen card",
        "still known while it is read again"
    );
    app.shell
        .show_the_screen_with(Some(palaclips_engine::encode::AdapterInfo {
            name: "Other card".into(),
            ..card
        }));
    opened.receive(EngineEvent::SourceChanged {
        source_mode: palaclips_engine::events::SourceMode {
            width: 2560,
            height: 1440,
            refresh_hz: Some(60),
        },
    });
    opened.work_done();
    assert_eq!(output(), "Other card", "the source moved");
    app.shell.show_the_screen_with(None);
    opened.choose_section(Section::Replay);
    opened.choose_section(Section::Hardware);
    opened.work_done();
    assert_eq!(output(), "Inconnu");
}

#[test]
fn the_card_read_is_the_one_of_the_screen_captured() {
    let app = TestApp::with_engine("hardware-screen-captured");
    let other = palaclips_engine::config::CaptureTarget::Monitor {
        device_name: "other".into(),
        monitor_path: None,
    };
    app.core
        .update(|settings| settings.engine.capture = other.clone())
        .expect("another screen");
    let opened = Opened::on_settings(&app, Section::Hardware);
    opened.work_done();
    let read = app.shell.screens_read();
    assert!(!read.is_empty() && read.iter().all(|target| *target == other));
}

#[test]
fn an_active_automatic_fallback_takes_precedence_over_the_prediction() {
    let app = TestApp::with_engine("hardware-active");
    let opened = Opened::on_settings(&app, Section::Hardware);
    opened.believe_armed();
    let (_, integrated) = install_test_encoders(&app, &opened);
    let encoders = app.core.encoders().expect("encoders");
    let output = encoders
        .iter()
        .filter_map(|e| e.adapter.as_ref())
        .find(|card| card.id == integrated)
        .expect("integrated")
        .clone();
    let mut event = palaclips_app_core::testing::capture_of(app.core.config(), &[]);
    if let palaclips_engine::events::EngineEvent::CaptureStarted { active_encoder, .. } = &mut event
    {
        *active_encoder = EncoderChoice::Hardware;
    }
    app.receive(event);
    opened
        .page
        .settings()
        .quality()
        .set_test_output(Some(output));
    let shown = QualitySettings::get(opened.page.ui());
    assert_eq!(shown.get_output_device(), "Integrated");
    assert_eq!(shown.get_device(), "Discrete");
    assert!(shown.get_cross_adapter());
    assert_eq!(app.core.config().video.encoder, EncoderChoice::Auto);
    opened.receive(crate::testing::state_changed(EngineState::Idle));
    assert_eq!(shown.get_device(), "Integrated", "nothing is captured");
    assert!(!shown.get_cross_adapter());
}

#[test]
fn hardware_uses_the_cards_own_codecs_and_keeps_separate_recording_settings() {
    let app = TestApp::with_engine("hardware-choices");
    app.core
        .update(|settings| {
            let engine = &mut settings.engine;
            engine.record.video = Some(RecordVideo::from_video(&engine.video));
        })
        .expect("independent recording");
    let opened = Opened::on_settings(&app, Section::Hardware);
    opened.believe_armed();
    let (discrete, integrated) = install_test_encoders(&app, &opened);
    let shown = QualitySettings::get(opened.page.ui());
    let config = || opened.page.settings().draft().config();
    let device = || shown.get_questions().row_data(0).expect("device");
    assert_eq!(device().choices.row_count(), 4);
    opened.pick("Encodeur", "NVENC · Discrete");
    opened.work_done();
    assert_eq!(config().video.encoder, EncoderChoice::Device(discrete));
    assert_eq!(shown.get_capabilities().row_count(), 1);
    opened.item(AccessibleRole::Text, "h264_nvenc");
    opened.step("Encodeur", Key::DownArrow);
    assert_eq!(
        value(&opened, COMBOBOX, "Encodeur"),
        "Quick Sync · Integrated"
    );
    assert_eq!(config().video.encoder, EncoderChoice::Device(integrated));
    assert_eq!(shown.get_device(), "Integrated");
    assert_eq!(shown.get_capabilities().row_count(), 3);
    shown.invoke_answer(2, 1);
    opened.settle();
    assert_eq!(config().record_video().codec, VideoCodec::Hevc);
    assert_eq!(config().video.codec, VideoCodec::H264);
    shown.invoke_answer(1, 2);
    assert_eq!(config().video.codec, VideoCodec::H264, "AV1 disabled");
    opened.resize(900, 600);
    assert!(
        opened.reach_every_control() >= 7,
        "encoder and two codec groups"
    );
    opened.assert_every_language_fits(&app);
    shown.invoke_answer(0, 1);
    assert_eq!(config().record_video().codec, VideoCodec::H264);
    assert_eq!(config().video.encoder, EncoderChoice::Device(discrete));
    opened.settle();
    opened.item(AccessibleRole::Text, "h264_nvenc");
}

#[test]
fn hardware_draws_only_the_selected_encoders_supported_formats() {
    let app = TestApp::with_engine("hardware-table");
    app.core
        .set_language(palaclips_app_core::i18n::LanguageSetting::ZhCn)
        .expect("Chinese");
    let opened = Opened::on_settings(&app, Section::Hardware);
    opened.believe_armed();
    install_test_encoders(&app, &opened);
    let gpu = [
        ["H.264", "h264_qsv", "4:2:0", "8 位", "4096×2160"],
        ["HEVC", "hevc_qsv", "4:2:0", "10 位", "8192×4352"],
        ["HEVC", "hevc_qsv", "4:4:4", "10 位", "8192×5460*"],
    ];
    let cpu = [
        ["H.264", "h264_mf", "4:2:0", "8 位", "8192×8192*"],
        ["AV1", "libsvtav1", "4:2:0", "10 位", "16384×8704*"],
    ];
    for (choice, rows) in [
        ("Quick Sync · Integrated", &gpu[..]),
        ("软件编码", &cpu[..]),
        ("Quick Sync · Integrated", &gpu[..]),
    ] {
        opened.pick("编码器", choice);
        opened.work_done();
        assert_format_table(&opened, rows);
    }
    opened.click_on(AccessibleRole::Button, "开始检测");
    opened.settle();
    let shown = QualitySettings::get(opened.page.ui());
    assert!(
        shown
            .get_capabilities()
            .iter()
            .all(|row| row.limit == "检测中…" && row.chroma.is_empty() && row.depth.is_empty())
    );
}

#[test]
#[ignore = "requires two distinct H.264 GPUs and a primary display attached to one of them"]
fn real_display_and_second_gpu_update_the_hardware_warning() {
    let app = TestApp::with_engine("hardware-dual-display");
    app.core
        .update(|settings| {
            let video = &mut settings.engine.video;
            video.encoder = EncoderChoice::Auto;
            video.codec = VideoCodec::H264;
            video.resolution = OutputResolution::Height { height: 720 };
            video.fps = 60;
        })
        .expect("automatic 720p60");
    let config = app.core.config();
    let output = palaclips_engine::capture::output_adapter(&config.capture).expect("display");
    app.shell.show_the_screen_with(Some(output.clone()));
    let encoders = app.core.encoders().expect("hardware probes");
    let hardware = || {
        encoders
            .iter()
            .filter(|e| e.hardware && e.is_available() && e.codec == VideoCodec::H264)
            .filter_map(|e| e.adapter.as_ref())
    };
    assert!(hardware().any(|card| card.id == output.id));
    let other = hardware()
        .find(|card| card.id != output.id && card.name != output.name)
        .expect("second GPU with a different model name");
    let opened = Opened::on_settings(&app, Section::Hardware);
    let shown = QualitySettings::get(opened.page.ui());
    let check = |name: &str, crosses: bool| {
        assert_eq!(shown.get_output_device(), output.name.as_str());
        assert_eq!(shown.get_capture_device(), name);
        assert_eq!(shown.get_device(), name);
        assert_eq!(shown.get_cross_adapter(), crosses);
        assert_eq!(opened.footer().get_error(), "");
    };
    check(&output.name, false);
    for card in [other, &output] {
        let picker = shown.get_questions().row_data(0).expect("encoder");
        let row = picker
            .choices
            .iter()
            .find(|r| r.text.contains(&card.name))
            .expect("GPU");
        opened.pick("Encodeur", &row.text);
        opened.work_done();
        check(&card.name, card.id != output.id);
        assert_eq!(
            app.core.config().video.encoder,
            EncoderChoice::Device(card.id)
        );
    }
    opened.pick("Encodeur", "Automatique");
    opened.work_done();
    check(&output.name, false);
    assert_eq!(app.core.config().video.encoder, EncoderChoice::Auto);
}

#[test]
#[ignore = "requires a Windows display and a working hardware encoder"]
fn hardware_picker_saves_and_reloads_the_probed_card_and_software() {
    let app = TestApp::with_engine("hardware-save");
    let available = app.core.encoders().expect("probes");
    let card = available
        .iter()
        .filter(|e| e.is_available())
        .find_map(|e| e.adapter.as_ref())
        .expect("hardware encoder");
    app.core
        .update(|settings| {
            settings.engine.video.resolution = OutputResolution::Height { height: 720 };
            settings.engine.video.fps = 30;
        })
        .expect("720p30");
    let opened = Opened::on_settings(&app, Section::Hardware);
    let shown = QualitySettings::get(opened.page.ui());
    let picker = || shown.get_questions().row_data(0).expect("encoder");
    let row = picker()
        .choices
        .iter()
        .find(|row| row.text.contains(&card.name))
        .expect("probed card");
    let saved = || {
        palaclips_app_core::settings::load(&app.dir.join("settings.json"))
            .settings
            .engine
            .video
            .encoder
    };
    opened.pick("Encodeur", &row.text);
    opened.work_done();
    assert_eq!(opened.footer().get_error(), "");
    assert_eq!(saved(), EncoderChoice::Device(card.id));
    assert_eq!(shown.get_device(), card.name.as_str());
    opened.pick("Encodeur", "Logiciel");
    opened.work_done();
    assert_eq!(opened.footer().get_error(), "");
    assert_eq!(saved(), EncoderChoice::Cpu);
    assert_eq!(shown.get_device(), "CPU");
}

#[test]
fn a_format_that_could_not_be_measured_is_unknown_and_can_be_tested_again() {
    let app = TestApp::with_engine("hardware-unknown");
    let opened = Opened::on_settings(&app, Section::Hardware);
    opened.believe_armed();
    install_test_encoders(&app, &opened);
    opened.pick("Encodeur", "Logiciel · CPU");
    let encoders = app.core.encoders().expect("encoders");
    let quality = opened.page.settings().quality();
    let partly = FormatCapability {
        chroma: "4:2:0".into(),
        depth: 10,
        width: None,
        height: Some(2160),
        full_frame: false,
    };
    quality.set_formats(&encoders[3], Vec::new());
    quality.set_formats(&encoders[4], vec![partly]);
    opened.page.settings().refresh();
    let limits = || -> Vec<String> {
        let rows = QualitySettings::get(opened.page.ui()).get_capabilities();
        rows.iter().map(|row| row.limit.into()).collect()
    };
    assert_eq!(limits(), ["Inconnu", "—×2160"]);
    opened.click_on(AccessibleRole::Button, "Lancer le test");
    assert_eq!(limits(), ["Test…", "Test…"]);
}

#[test]
fn a_look_at_the_quality_does_not_lose_what_the_processor_lowered() {
    let app = TestApp::with_engine("hardware-look");
    let opened = Opened::on_settings(&app, Section::Hardware);
    install_test_encoders(&app, &opened);
    let fps = || opened.page.settings().draft().config().video.fps;
    let before = fps();
    opened.pick("Encodeur", "Logiciel · CPU");
    opened.work_done();
    assert_eq!((before, fps()), (60, 30));
    for section in [Section::Replay, Section::Hardware] {
        opened.choose_section(section);
        opened.work_done();
    }
    opened.believe_armed();
    opened.pick("Encodeur", "NVENC · Discrete");
    assert_eq!(fps(), before);
}

#[test]
fn giving_up_a_card_for_the_processor_lowers_the_video() {
    let app = TestApp::with_engine("hardware-restored");
    let opened = Opened::on_settings(&app, Section::Hardware);
    let (_, integrated) = install_test_encoders(&app, &opened);
    let mut encoders = app.core.encoders().expect("encoders");
    encoders.remove(0);
    app.use_encoders(encoders);
    let chosen = app.core.update(|settings| {
        settings.engine.video.encoder = EncoderChoice::Device(integrated);
        settings.engine.video.fps = 144;
    });
    chosen.expect("settings");
    opened.choose_section(Section::Replay);
    opened.choose_section(Section::Hardware);
    opened.work_done();
    opened.believe_armed();
    opened.click_on(AccessibleRole::Button, "Valeurs par défaut…");
    opened.click_on(AccessibleRole::Button, "Rétablir");
    let config = opened.page.settings().draft().config();
    assert_eq!(config.video.encoder, EncoderChoice::Auto);
    assert_eq!(config.video.fps, 30);
}

#[test]
fn leaving_the_section_or_the_page_stops_the_measure() {
    let app = TestApp::with_engine("hardware-left");
    let opened = Opened::on_settings(&app, Section::Hardware);
    install_test_encoders(&app, &opened);
    let encoders = app.core.encoders().expect("encoders");
    let quality = opened.page.settings().quality();
    let begin = || {
        let running = quality.pretend_to_measure(&encoders[0]);
        assert!(!running.load(Ordering::Relaxed));
        running
    };
    let running = begin();
    opened.choose_section(Section::Games);
    assert!(running.load(Ordering::Relaxed));
    opened.choose_section(Section::Hardware);
    let running = begin();
    opened.page.settings().hide();
    assert!(running.load(Ordering::Relaxed));
}

#[test]
fn the_quality_lowered_for_the_processor_is_kept_once_the_page_is_left() {
    let app = TestApp::with_engine("hardware-forgotten");
    let opened = Opened::on_settings(&app, Section::Hardware);
    install_test_encoders(&app, &opened);
    opened.pick("Encodeur", "Logiciel · CPU");
    opened.work_done();
    for section in [Section::Games, Section::Hardware] {
        opened.choose_section(section);
        opened.work_done();
    }
    opened.believe_armed();
    opened.pick("Encodeur", "NVENC · Discrete");
    assert_eq!(opened.page.settings().draft().config().video.fps, 30);
}

#[test]
fn the_usual_settings_give_the_card_its_quality_back() {
    let app = TestApp::with_engine("hardware-given-back");
    let opened = Opened::on_settings(&app, Section::Hardware);
    opened.believe_armed();
    install_test_encoders(&app, &opened);
    let video = || opened.page.settings().draft().config().video;
    let before = video();
    opened.pick("Encodeur", "Logiciel · CPU");
    assert_eq!(video().fps, 30);
    opened.click_on(AccessibleRole::Button, "Valeurs par défaut…");
    opened.click_on(AccessibleRole::Button, "Rétablir");
    assert_eq!(video(), before);
}

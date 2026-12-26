use palaclips_app_core::testing::capture_started;
use palaclips_engine::EngineConfig;
use palaclips_engine::config::{
    AdapterId, AdapterLocation, AudioCodec, EncoderChoice, OutputResolution, RecordVideo,
    ReplayStorage, VideoCodec, VideoQuality,
};
use palaclips_engine::encode::{EncoderInfo, Size};
use palaclips_engine::engine::estimate_replay_of;
use slint::platform::Key;

use super::storage::refusing_folder;
use super::*;
use crate::dialogs::PICKED;
use crate::testing::ask_focus;
use crate::ui::{Capture, QualitySettings, Status};

const COMBOBOX: AccessibleRole = AccessibleRole::Combobox;
const RADIO: AccessibleRole = AccessibleRole::RadioButton;
const SPINBOX: AccessibleRole = AccessibleRole::Spinbox;
const TAB: AccessibleRole = AccessibleRole::Tab;

impl Opened {
    pub(super) fn on_quality(app: &TestApp, tab: &str) -> Self {
        let opened = Self::on_settings(app, Section::Replay);
        opened.click_on(TAB, tab);
        opened.work_done();
        opened
    }

    fn unfold(&self) {
        self.show_the_whole_section();
        self.click_on(AccessibleRole::Button, "Avancé");
        self.settle();
    }

    fn step(&self, question: &str, key: Key) {
        let list = self.item(COMBOBOX, question);
        assert!(ask_focus(self.window(), &list), "{question}");
        self.press(key);
        self.work_done();
    }

    fn type_in(&self, field: &str, text: &str) {
        self.click_on(SPINBOX, field);
        self.type_over(text);
        self.press(Key::Return);
        self.work_done();
    }

    fn choose_answer(&self, answer: &str) {
        self.click_on(RADIO, answer);
        self.work_done();
    }

    fn estimate(&self) -> String {
        let shown = QualitySettings::get(self.page.ui());
        shown.get_estimate().said.into()
    }

    fn details(&self) -> Vec<String> {
        let lines = QualitySettings::get(self.page.ui()).get_details();
        lines.iter().map(|line| line.said.into()).collect()
    }

    // The machine of the test has a screen of its own.
    pub(super) fn believe_the_screen(&self, config: &EngineConfig) {
        let screen = Size::new(2560, 1440);
        let replay = estimate_replay_of(config, screen);
        let recording = config
            .records_separately()
            .then(|| estimate_replay_of(&config.for_recording(), screen));
        let quality = self.page.settings().quality();
        quality.estimated((Some(replay), recording));
        self.settle();
    }
}

fn chosen_tab(opened: &Opened) -> String {
    let tabs = opened.items(TAB).into_iter();
    let mut chosen = tabs.filter(|tab| is(tab, AccessibleStringProperty::ItemSelected));
    chosen.next().map(|tab| label(&tab)).unwrap_or_default()
}

fn value(opened: &Opened, role: AccessibleRole, name: &str) -> String {
    let control = opened.item(role, name);
    let value = control.accessible_string_property(AccessibleStringProperty::Value);
    value.unwrap_or_default().into()
}

fn encoder(codec: VideoCodec, hardware: bool) -> EncoderInfo {
    EncoderInfo {
        adapter: None,
        name: format!("{codec:?}"),
        description: String::new(),
        codec,
        hardware,
        failure: None,
    }
}

#[test]
fn the_keys_go_from_one_tab_to_the_next_and_the_focus_follows() {
    let app = TestApp::new("quality-tabs");
    let opened = Opened::on_quality(&app, "Replay");
    for (key, expected) in [
        (Key::RightArrow, "Enregistrement"),
        (Key::RightArrow, "Replay"),
        (Key::LeftArrow, "Enregistrement"),
        (Key::Home, "Replay"),
        (Key::End, "Enregistrement"),
    ] {
        opened.press(key);
        assert_eq!(chosen_tab(&opened), expected);
        opened.assert_focus(TAB, expected);
    }
    opened.choose_section(Section::Storage);
    opened.choose_section(Section::Replay);
    assert_eq!(chosen_tab(&opened), "Enregistrement");
}

#[test]
fn an_alert_leads_to_the_folded_setting_that_fixes_it() {
    let app = TestApp::new("quality-alert");
    let opened = Opened::at(&app, Place::Status);
    let priority = || {
        opened.show_the_whole_section();
        let choices = opened.items(RADIO);
        choices
            .iter()
            .any(|choice| label(choice) == "Priorité à la capture")
    };
    Status::get(opened.page.ui()).invoke_open_fix("cpu_encoder_overloaded".into());
    opened.work_done();
    assert_eq!(opened.part_shown(), SettingsPart::Replay);
    assert!(!priority());
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    Status::get(opened.page.ui()).invoke_open_fix("capture_gpu_saturated".into());
    opened.work_done();
    assert_eq!(opened.part_shown(), SettingsPart::Replay);
    assert!(priority());
}

#[test]
fn a_link_leads_to_its_tab_and_the_focus_to_the_estimate() {
    let app = TestApp::new("quality-link");
    let opened = Opened::at(&app, Place::Status);
    let led_to = |tab: &str| {
        opened.work_done();
        assert_eq!(opened.part_shown(), SettingsPart::Replay);
        assert_eq!(chosen_tab(&opened), tab);
        opened.assert_focus(AccessibleRole::ListItem, &opened.estimate());
        assert!(!QualitySettings::get(opened.page.ui()).get_arrived());
    };
    Status::get(opened.page.ui()).invoke_open_recording_quality();
    led_to("Enregistrement");
    let shell = Shell::get(opened.page.ui());
    shell.invoke_open_view(Place::Capture);
    Capture::get(opened.page.ui()).invoke_open_quality();
    led_to("Replay");
    shell.invoke_open_view(Place::Capture);
    opened.settle();
    Capture::get(opened.page.ui()).invoke_open_quality();
    led_to("Replay");
    shell.invoke_open_view(Place::Capture);
    opened.settle();
    shell.invoke_open_view(Place::Settings);
    opened.work_done();
    let line = opened.item(AccessibleRole::ListItem, &opened.estimate());
    assert!(!crate::testing::has_focus(opened.window(), &line));
}

#[test]
fn what_is_chosen_for_the_replay_is_saved_at_once() {
    let app = TestApp::with_engine("quality-replay");
    let opened = Opened::on_quality(&app, "Replay");
    let config = || app.core.config();
    let before = config();
    opened.step("Durée du replay", Key::DownArrow);
    assert!(config().replay.duration_secs > before.replay.duration_secs);
    opened.choose_answer("Légère");
    assert_eq!(config().video.quality, VideoQuality::Light);
    opened.press(Key::RightArrow);
    opened.work_done();
    opened.assert_focus(RADIO, "Personnalisée");
    opened.type_in("Débit en mégabits", "25");
    let video = config().video;
    assert_eq!(
        (video.quality, video.bitrate_kbps),
        (VideoQuality::Custom, 25_000)
    );
    opened.unfold();
    opened.click_on(COMBOBOX, "Après l'appui");
    opened.click_on(AccessibleRole::ListItem, "Personnalisé");
    opened.work_done();
    assert_eq!(config().replay.after_secs, 20);
    opened.type_in("Après l'appui, en secondes", "45");
    assert_eq!(config().replay.after_secs, 45);
    assert_eq!(value(&opened, COMBOBOX, "Après l'appui"), "Personnalisé");
    opened.choose_answer("Sur le disque");
    assert_eq!(config().replay.storage, ReplayStorage::Disk);
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn a_typed_rate_of_the_list_gives_the_focus_back_to_the_list() {
    let app = TestApp::with_engine("quality-rate");
    let change = app.core.update(|settings| {
        let video = &mut settings.engine.video;
        video.fps = 75;
        // Any encoder takes the rates below at this size.
        video.resolution = OutputResolution::Height { height: 360 };
    });
    change.expect("changed");
    let opened = Opened::on_quality(&app, "Replay");
    let fps = || app.core.config().video.fps;
    let free = "Images par seconde, valeur personnalisée";
    assert_eq!(
        value(&opened, COMBOBOX, "Images par seconde"),
        "Personnalisé"
    );
    assert_eq!(value(&opened, SPINBOX, free), "75");
    opened.type_in(free, "90");
    assert_eq!(fps(), 90);
    opened.assert_focus(SPINBOX, free);
    opened.type_in(free, "120");
    assert_eq!(fps(), 120);
    assert_eq!(value(&opened, COMBOBOX, "Images par seconde"), "120 i/s");
    opened.assert_focus(COMBOBOX, "Images par seconde");
    let fields = opened.items(SPINBOX);
    assert!(fields.iter().all(|field| label(field) != free));
}

#[test]
fn a_recording_of_its_own_leaves_the_replay_alone() {
    let app = TestApp::with_engine("quality-recording");
    let opened = Opened::on_quality(&app, "Enregistrement");
    let config = || app.core.config();
    let replay = config().video;
    assert!(opened.items(COMBOBOX).is_empty());
    opened.click_on(AccessibleRole::Switch, "Comme le replay");
    opened.work_done();
    assert_eq!(
        config().record.video,
        Some(RecordVideo::from_video(&replay))
    );
    opened.step("Images par seconde (enregistrement)", Key::UpArrow);
    assert!(config().record_video().fps < replay.fps);
    assert_eq!(config().video, replay);
    opened.click_on(AccessibleRole::Switch, "Comme le replay");
    opened.work_done();
    assert_eq!(config().record.video, None);
    assert!(opened.items(COMBOBOX).is_empty());
}

#[test]
fn a_change_that_waits_is_marked_on_its_tab() {
    let app = TestApp::with_engine("quality-waits");
    let opened = Opened::on_quality(&app, "Replay");
    opened.believe_armed();
    let names = || -> Vec<String> { opened.items(TAB).iter().map(label).collect() };
    opened.choose_answer("Légère");
    let waits = "Replay, changements non appliqués";
    assert_eq!(names(), [waits, "Enregistrement"]);
    assert_ne!(opened.footer().get_warning(), "");
    opened.click_on(TAB, "Enregistrement");
    assert_eq!(names(), [waits, "Enregistrement"]);
    opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
    opened.work_done();
    assert_eq!(names(), ["Replay", "Enregistrement"]);
}

#[test]
fn the_processor_takes_what_it_can_and_the_graphics_card_gives_it_back() {
    let app = TestApp::with_engine("quality-encoder");
    let opened = Opened::on_quality(&app, "Replay");
    opened.click_on(AccessibleRole::Button, "Matériel");
    opened.work_done();
    assert_eq!(opened.part_shown(), SettingsPart::Hardware);
    // A save tries the encoders of the machine: an armed replay keeps the choices on the page.
    opened.believe_armed();
    let config = || opened.page.settings().draft().config();
    let quality = opened.page.settings().quality();
    let processor = vec![encoder(VideoCodec::H264, false)];
    let mut both = processor.clone();
    both.push(encoder(VideoCodec::H264, true));
    quality.encoders_read(Ok(both));
    opened.settle();
    let before = config().video;
    opened.step("Encodeur", Key::DownArrow);
    assert_eq!(config().video.encoder, EncoderChoice::Hardware);
    opened.step("Encodeur", Key::DownArrow);
    assert_eq!(config().video.encoder, EncoderChoice::Cpu);
    assert_eq!(config().video.fps, 30);
    opened.step("Encodeur", Key::UpArrow);
    assert_eq!(config().video.fps, before.fps);
    opened.step("Encodeur", Key::UpArrow);
    quality.encoders_read(Ok(processor));
    opened.settle();
    let questions = QualitySettings::get(opened.page.ui()).get_questions();
    let encoder = questions.row_data(0).expect("encoder");
    assert!(encoder.choices.row_data(1).expect("graphics").disabled);
    assert!(encoder.warns && encoder.help.starts_with("Aucun encodeur"));
    opened.step("Encodeur", Key::DownArrow);
    assert_eq!(config().video.encoder, EncoderChoice::Cpu);
}

// Checking the model alone misses an empty Text inside a repeated table cell.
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

fn install_test_encoders(opened: &Opened) -> (AdapterId, AdapterId) {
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
    let format = |chroma: &str, depth, width, height, full_frame| {
        palaclips_engine::encode::FormatCapability {
            chroma: chroma.into(),
            depth,
            width: Some(width),
            height: Some(height),
            full_frame,
        }
    };
    let quality = opened.page.settings().quality();
    quality.set_formats(&adapters[0], vec![format("4:2:0", 8, 4096, 4096, true)]);
    quality.set_formats(&adapters[1], vec![format("4:2:0", 8, 4096, 2160, true)]);
    quality.set_formats(
        &adapters[2],
        vec![
            format("4:2:0", 10, 8192, 4352, true),
            format("4:4:4", 10, 8192, 5460, true),
        ],
    );
    quality.set_formats(&adapters[3], vec![format("4:2:0", 8, 8192, 8192, true)]);
    quality.set_formats(&adapters[4], vec![format("4:2:0", 10, 16384, 8704, false)]);
    quality.encoders_read(Ok(adapters));
    opened.settle();
    (discrete.id, integrated.id)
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
    let (discrete, integrated) = install_test_encoders(&opened);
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
    install_test_encoders(&opened);
    let gpu = [
        ["H.264", "h264_qsv", "4:2:0", "8 位", "4096 × 2160"],
        ["HEVC", "hevc_qsv", "4:2:0", "10 位", "8192 × 4352"],
        ["HEVC", "hevc_qsv", "4:4:4", "10 位", "8192 × 5460"],
    ];
    let cpu = [
        ["H.264", "h264_mf", "4:2:0", "8 位", "8192 × 8192"],
        ["AV1", "libsvtav1", "4:2:0", "10 位", "16384 × 8704*"],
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
    opened.click_on(AccessibleRole::Button, "重新检测");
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
fn a_buffer_too_large_for_the_memory_goes_to_the_disk() {
    let app = TestApp::with_engine("quality-memory");
    let change = app.core.update(|settings| {
        settings.engine.replay.duration_secs = 3_600;
        settings.engine.video.quality = VideoQuality::Custom;
        settings.engine.video.bitrate_kbps = 200_000;
    });
    change.expect("changed");
    let opened = Opened::on_quality(&app, "Replay");
    opened.believe_the_screen(&app.core.config());
    let alert = || QualitySettings::get(opened.page.ui()).get_ram_alert();
    assert!(alert().starts_with("Ce replay prendrait"));
    opened.click_on(TAB, "Enregistrement");
    assert_eq!(alert(), "");
    opened.click_on(TAB, "Replay");
    let button = opened.item(AccessibleRole::Button, "Garder le replay");
    assert!(ask_focus(opened.window(), &button));
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(app.core.config().replay.storage, ReplayStorage::Disk);
    assert_eq!(alert(), "");
    opened.assert_focus(AccessibleRole::ListItem, &opened.estimate());
}

impl Opened {
    fn browse_for_the_buffer(&self, picked: Option<&std::path::Path>) {
        PICKED.set(picked.map(Into::into));
        self.click_on(AccessibleRole::Button, "Parcourir…");
        self.work_done();
    }

    // Empty for a buffer in memory.
    fn buffer_folder(&self) -> String {
        let questions = QualitySettings::get(self.page.ui()).get_advanced();
        let folders = questions.iter().map(|question| question.folder.to_string());
        folders.filter(|folder| !folder.is_empty()).collect()
    }
}

#[test]
fn a_buffer_on_disk_goes_to_the_folder_chosen() {
    let app = TestApp::with_engine("quality-buffer-folder");
    let opened = Opened::on_quality(&app, "Replay");
    let chosen = || app.core.config().replay.disk_dir;
    opened.unfold();
    assert_eq!(opened.buffer_folder(), "");
    opened.choose_answer("Sur le disque");
    let default_folder = palaclips_engine::paths::replay_spool_dir().expect("folder");
    assert_eq!(opened.buffer_folder(), *default_folder.to_string_lossy());
    opened.browse_for_the_buffer(None);
    assert_eq!(chosen(), None);

    let other = app.dir.join("other");
    std::fs::create_dir(&other).expect("dir");
    opened.browse_for_the_buffer(Some(&other));
    assert_eq!(chosen(), Some(other.clone()));
    let own = std::path::PathBuf::from(opened.buffer_folder());
    assert_eq!(own.parent(), Some(&*other), "a folder of its own");

    let blocked = app.dir.join("blocked");
    let own_name = own.file_name().expect("name");
    std::fs::create_dir(&blocked).expect("dir");
    std::fs::write(blocked.join(own_name), "a file").expect("file");
    opened.browse_for_the_buffer(Some(&blocked));
    assert_ne!(opened.footer().get_error(), "");
    assert_eq!(chosen(), Some(other.clone()));

    opened.browse_for_the_buffer(Some(&refusing_folder(&app)));
    let error = opened.footer().get_error();
    assert!(error.starts_with("PalaClips ne peut pas"), "{error}");
    assert_eq!(chosen(), Some(other));
    opened.choose_answer("En RAM");
    assert_eq!(opened.buffer_folder(), "");
}

#[test]
fn the_codec_of_the_sound_is_chosen_for_every_file() {
    let app = TestApp::with_engine("quality-sound-codec");
    let opened = Opened::on_quality(&app, "Enregistrement");
    opened.unfold();
    for codec in [AudioCodec::Opus, AudioCodec::Aac] {
        opened.choose_answer(codec.label());
        assert_eq!(app.core.config().audio.codec, codec);
    }
}

#[test]
fn another_buffer_folder_waits_while_the_replay_runs() {
    let app = TestApp::with_engine("quality-buffer-waits");
    let change = app
        .core
        .update(|settings| settings.engine.replay.storage = ReplayStorage::Disk);
    change.expect("changed");
    let opened = Opened::on_quality(&app, "Replay");
    opened.believe_armed();
    opened.unfold();
    opened.browse_for_the_buffer(Some(&app.dir));
    assert_ne!(opened.footer().get_warning(), "");
    assert_eq!(app.core.config().replay.disk_dir, None);
    assert_ne!(opened.buffer_folder(), "");
}

#[test]
fn another_source_has_its_size_estimated_again() {
    let app = TestApp::new("quality-source");
    let opened = Opened::on_quality(&app, "Replay");
    let small = estimate_replay_of(&app.core.config(), Size::new(642, 362));
    let quality = opened.page.settings().quality();
    quality.estimated((Some(small), None));
    opened.settle();
    assert!(opened.details()[0].starts_with("642×362"));
    opened.receive(capture_started(&[]));
    opened.work_done();
    assert!(!opened.details()[0].starts_with("642×362"));
}

#[test]
fn every_control_of_the_quality_section_can_be_reached() {
    let app = TestApp::new("quality-reach");
    let change = app.core.update(|settings| {
        let engine = &mut settings.engine;
        engine.video.quality = VideoQuality::Custom;
        engine.video.fps = 75;
        engine.replay.after_secs = 30;
        engine.record.video = Some(RecordVideo::from_video(&engine.video));
    });
    change.expect("changed");
    let opened = Opened::on_settings(&app, Section::Replay);
    opened.resize(900, 600);
    opened.believe_the_screen(&app.core.config());
    for (tab, folded, least) in [
        ("Replay", true, 20),
        // The six encoder and codec radio buttons moved to Hardware.
        // A link and a section entry now lead to that page.
        ("Replay", false, 36),
        ("Enregistrement", false, 36),
        ("Enregistrement", true, 20),
    ] {
        opened.click_on(TAB, tab);
        if QualitySettings::get(opened.page.ui()).get_unfolded() == folded {
            opened.unfold();
            opened.resize(900, 600);
            opened.press(Key::Home);
        }
        opened.item(AccessibleRole::Button, "Matériel");
        let controls = opened.reach_every_control();
        assert!(controls >= least, "{tab} {folded} {controls}");
        opened.assert_every_language_fits(&app);
    }
}

#[test]
fn the_folded_settings_stay_open_from_one_tab_to_the_other() {
    let app = TestApp::with_engine("quality-advanced");
    let opened = Opened::on_quality(&app, "Replay");
    let fold = || opened.item(AccessibleRole::Button, "Avancé");
    let expanded = || is(&fold(), AccessibleStringProperty::Expanded);
    let told = || {
        let told = fold().accessible_string_property(AccessibleStringProperty::Description);
        String::from(told.unwrap_or_default())
    };
    let advanced = || QualitySettings::get(opened.page.ui()).get_advanced();
    assert!(!expanded());
    assert_eq!(advanced().row_count(), 0);
    assert_eq!(told(), "");
    opened.unfold();
    assert!(expanded());
    opened.choose_answer("Opus");
    opened.click_on(TAB, "Enregistrement");
    assert!(expanded());
    let shared = advanced().iter().position(|row| row.opens_the_shared);
    assert_eq!(shared, Some(0));
    opened.unfold();
    assert_eq!(advanced().row_count(), 0);
    assert_eq!(told(), "Modifiés : Codec audio");
    opened.assert_focus(AccessibleRole::Button, "Avancé");
}

#[test]
fn a_setting_tells_a_screen_reader_that_it_restarts_the_replay() {
    let app = TestApp::with_engine("quality-restarts");
    let opened = Opened::on_quality(&app, "Replay");
    let told = |role, name: &str| {
        let control = opened.item(role, name);
        let told = control.accessible_string_property(AccessibleStringProperty::Description);
        String::from(told.unwrap_or_default())
    };
    let restarts = "Redémarre le replay armé";
    assert_eq!(told(COMBOBOX, "Images par seconde"), restarts);
    assert_eq!(told(COMBOBOX, "Durée du replay"), "");
}

#[test]
fn every_setting_that_restarts_the_replay_is_marked_on_the_screen() {
    let app = TestApp::with_engine("quality-every-mark");
    let on_disk = app
        .core
        .update(|settings| settings.engine.replay.storage = ReplayStorage::Disk);
    on_disk.expect("changed");
    let opened = Opened::on_quality(&app, "Replay");
    opened.resize(1180, 3000);
    opened.unfold();
    let shown = QualitySettings::get(opened.page.ui());
    let (easy, advanced) = (shown.get_questions(), shown.get_advanced());
    let expected: Vec<(String, bool)> = easy
        .iter()
        .chain(advanced.iter())
        .map(|question| (question.name.into(), question.restarts))
        .collect();
    assert!(expected.iter().any(|(_, restarts)| !restarts));
    let controls: Vec<_> = [COMBOBOX, AccessibleRole::RadioGroup]
        .into_iter()
        .flat_map(|role| opened.items(role))
        .collect();
    for (name, restarts) in expected {
        let control = controls.iter().find(|control| label(control) == name);
        let control = control.unwrap_or_else(|| panic!("{name}"));
        let told = control.accessible_string_property(AccessibleStringProperty::Description);
        let marked = told
            .unwrap_or_default()
            .contains("Redémarre le replay armé");
        assert_eq!(marked, restarts, "{name}");
    }
}

use palaclips_engine::EngineConfig;
use palaclips_engine::config::{AudioSettings, ReplaySettings, VideoSettings};

use crate::hotkeys::Hotkeys;
use crate::view::destination::Section;
use crate::view::settings::general::{Choice, Preferences};

pub fn restored(section: Section, config: &EngineConfig) -> EngineConfig {
    let usual = EngineConfig::default();
    let mut restored = config.clone();
    match section {
        Section::Replay => {
            restored.replay = ReplaySettings {
                arm_on_startup: config.replay.arm_on_startup,
                ..usual.replay
            };
            restored.video = VideoSettings {
                encoder: config.video.encoder,
                codec: config.video.codec,
                capture_cursor: config.video.capture_cursor,
                draw_border: config.video.draw_border,
                ..usual.video
            };
            restored.audio = AudioSettings {
                codec: usual.audio.codec,
                bitrate_kbps: usual.audio.bitrate_kbps,
                ..restored.audio
            };
            restored.record = usual.record;
        }
        Section::Hardware => {
            restored.video.encoder = usual.video.encoder;
            restored.video.codec = usual.video.codec;
            if let Some(video) = restored.record.video.as_mut() {
                video.codec = usual.video.codec;
            }
        }
        Section::Games => restored.games = usual.games,
        Section::Storage => restored.storage = usual.storage,
        Section::General => restored.replay.arm_on_startup = usual.replay.arm_on_startup,
        Section::Hotkeys | Section::Playback => {}
    }
    restored
}

// What is left to save for the section to be as it was at first.
pub fn choices(section: Section, shown: &Preferences) -> Vec<Choice> {
    let usual = Preferences::usual();
    let choices = match section {
        Section::General => vec![
            Choice::Autostart(false),
            Choice::AutoArm(usual.auto_arm.enabled),
            Choice::AutoArmDelay(usual.auto_arm.delay_secs),
            Choice::OnClose(usual.on_close),
            Choice::Sound(usual.sound),
            Choice::Toast(usual.toast),
            Choice::Theme(usual.theme),
            Choice::Language(usual.language),
        ],
        Section::Playback => vec![
            Choice::Opening(usual.opening),
            Choice::PlayOnClick(usual.play_on_click),
            Choice::AskBeforeReplacing(usual.ask_before_replacing),
            Choice::Discord(usual.discord),
        ],
        Section::Replay
        | Section::Hardware
        | Section::Games
        | Section::Hotkeys
        | Section::Storage => Vec::new(),
    };
    let unknown =
        |choice: &Choice| shown.autostart.is_none() && matches!(choice, Choice::Autostart(_));
    let choices = choices.into_iter().filter(|choice| !unknown(choice));
    choices
        .filter(|choice| shown.with(*choice) != *shown)
        .collect()
}

pub fn can_be_restored(
    section: Section,
    config_changes: bool,
    shown: &Preferences,
    hotkeys: &Hotkeys,
) -> bool {
    config_changes
        || !choices(section, shown).is_empty()
        || (section == Section::Hotkeys && *hotkeys != Hotkeys::default())
}

pub fn question_key(section: Section) -> &'static str {
    match section {
        Section::Games => "settings.defaults.games",
        Section::Storage => "settings.defaults.storage",
        Section::Replay
        | Section::Hardware
        | Section::Hotkeys
        | Section::Playback
        | Section::General => "settings.defaults.question",
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::{
        AudioCodec, CaptureTarget, EncoderChoice, GameSettings, GpuPriority, OutputResolution,
        RecordSettings, RecordSplit, RecordVideo, ReplayStorage, StorageSettings, VideoCodec,
        VideoQuality,
    };

    use super::*;
    use crate::i18n::LanguageSetting;
    use crate::settings::{AutoArm, DiscordPlan, OnClose, Opening, Theme};

    // A field added to the engine does not build here until a section gives it back, or another page has it.
    fn all_changed() -> EngineConfig {
        let usual = EngineConfig::default();
        EngineConfig {
            replay: ReplaySettings {
                arm_on_startup: false,
                duration_secs: 120,
                after_secs: 10,
                storage: ReplayStorage::Disk,
                disk_dir: Some("D:\\Buffer".into()),
            },
            video: VideoSettings {
                fps: 30,
                resolution: OutputResolution::Height { height: 720 },
                codec: VideoCodec::Av1,
                encoder: EncoderChoice::Cpu,
                quality: VideoQuality::Custom,
                bitrate_kbps: 12_000,
                keyframe_interval_secs: 4.0,
                capture_cursor: !usual.video.capture_cursor,
                draw_border: !usual.video.draw_border,
                gpu_priority: GpuPriority::Capture,
            },
            record: RecordSettings {
                include_replay: !usual.record.include_replay,
                split: RecordSplit::Size { megabytes: 700 },
                video: Some(RecordVideo::from_video(&usual.video)),
            },
            storage: StorageSettings {
                clips_dir: Some("D:\\Clips".into()),
                game_names: [("game.exe".to_owned(), "Game".to_owned())].into(),
                quota_gb: Some(50),
            },
            games: GameSettings {
                always: vec!["game.exe".into()],
                ignored: vec!["editor.exe".into()],
            },
            audio: AudioSettings {
                codec: AudioCodec::Opus,
                bitrate_kbps: 320,
                record_microphone: !usual.audio.record_microphone,
                ..usual.audio
            },
            capture: CaptureTarget::Window {
                exe_name: "game.exe".into(),
                title_hint: None,
            },
            ..usual
        }
    }

    fn preferences_changed() -> Preferences {
        Preferences {
            autostart: Some(true),
            sound: false,
            toast: false,
            opening: Opening::Everything,
            play_on_click: true,
            ask_before_replacing: false,
            discord: DiscordPlan::Nitro,
            auto_arm: AutoArm {
                enabled: true,
                delay_secs: 300,
            },
            on_close: OnClose::Quit,
            theme: Theme::Light,
            language: LanguageSetting::Es,
        }
    }

    #[test]
    fn the_sections_together_give_back_all_but_what_other_pages_hold() {
        let changed = all_changed();
        let sections = Section::ALL.into_iter();
        let given_back = sections.fold(changed.clone(), |config, section| {
            restored(section, &config)
        });
        let usual = EngineConfig::default();
        let expected = EngineConfig {
            capture: changed.capture,
            audio: AudioSettings {
                record_microphone: changed.audio.record_microphone,
                ..usual.audio
            },
            video: VideoSettings {
                capture_cursor: changed.video.capture_cursor,
                draw_border: changed.video.draw_border,
                ..usual.video
            },
            ..usual
        };
        assert_eq!(given_back, expected);
    }

    #[test]
    fn the_two_sections_of_preferences_give_them_all_back() {
        let sections = Section::ALL.into_iter();
        let given_back = sections.fold(preferences_changed(), |shown, section| {
            let choices = choices(section, &shown).into_iter();
            choices.fold(shown, Preferences::with)
        });
        assert_eq!(given_back, Preferences::usual());
    }

    #[test]
    fn a_section_leaves_the_others_as_they_are() {
        for section in Section::ALL {
            let config = restored(section, &all_changed());
            let left = choices(section, &preferences_changed()).into_iter();
            let shown = left.fold(preferences_changed(), Preferences::with);
            let hotkeys = Hotkeys {
                save_replay: Some("F9".into()),
                ..Hotkeys::default()
            };
            let offered = |section, hotkeys: &Hotkeys| {
                let changes = restored(section, &config) != config;
                can_be_restored(section, changes, &shown, hotkeys)
            };
            for other in Section::ALL.into_iter().filter(|other| *other != section) {
                assert!(offered(other, &hotkeys), "{section:?} {other:?}");
            }
            assert!(!offered(section, &Hotkeys::default()));
        }
    }

    #[test]
    fn nothing_is_offered_while_everything_is_as_it_was_at_first() {
        let config = EngineConfig::default();
        let usual = Preferences::usual();
        let without_an_answer = Preferences {
            autostart: None,
            ..usual
        };
        for shown in [usual, without_an_answer] {
            for section in Section::ALL {
                let changes = restored(section, &config) != config;
                let offered = can_be_restored(section, changes, &shown, &Hotkeys::default());
                assert!(!offered, "{section:?}");
            }
        }
    }
}

use crate::config::EngineConfig;

pub fn needs_restart(old: &EngineConfig, new: &EngineConfig) -> bool {
    old.capture != new.capture
        || old.video != new.video
        || !old.audio.same_sources(&new.audio)
        || !old.replay.same_place(&new.replay)
        || old.games != new.games
}

pub(super) fn changed_sections(old: &EngineConfig, new: &EngineConfig) -> Vec<&'static str> {
    [
        ("capture", old.capture != new.capture),
        ("video", old.video != new.video),
        ("audio", old.audio != new.audio),
        ("replay", old.replay != new.replay),
        ("record", old.record != new.record),
        ("storage", old.storage != new.storage),
        ("games", old.games != new.games),
    ]
    .into_iter()
    .filter_map(|(name, changed)| changed.then_some(name))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppTrack, AudioCodec, AudioSettings, CaptureTarget, ReplayStorage};
    use crate::engine::track_descriptors;

    #[test]
    fn every_setting_of_the_capture_and_of_the_games_restarts() {
        let before = EngineConfig::default();
        let changes: [fn(&mut EngineConfig); 5] = [
            |config| {
                config.capture = CaptureTarget::Window {
                    exe_name: "game.exe".into(),
                    title_hint: None,
                };
            },
            |config| config.video.capture_cursor ^= true,
            |config| config.video.draw_border ^= true,
            |config| config.games.always.push("game.exe".into()),
            |config| config.games.ignored.push("editor.exe".into()),
        ];
        for (place, change) in changes.into_iter().enumerate() {
            let mut after = before.clone();
            change(&mut after);
            assert!(needs_restart(&before, &after), "{place}");
        }
    }

    #[test]
    fn every_setting_of_the_sound_restarts_except_a_name() {
        let before = EngineConfig {
            audio: AudioSettings {
                app_tracks: vec![AppTrack {
                    exe_name: "chat.exe".into(),
                    label: "Chat".into(),
                    enabled: true,
                    sync_offset_ms: 0,
                }],
                ..AudioSettings::default()
            },
            ..EngineConfig::default()
        };
        // A new field has to be added to one of the two lists.
        let AudioSettings {
            codec: _,
            bitrate_kbps: _,
            record_full_mix: _,
            full_mix_label: _,
            output_device_id: _,
            full_mix_sync_offset_ms: _,
            desktop_in_full_mix: _,
            desktop_excludes_palaclips: _,
            record_microphone: _,
            microphone_label: _,
            microphone_device_id: _,
            microphone_gain_db: _,
            microphone_sync_offset_ms: _,
            microphone_in_full_mix: _,
            app_tracks: _,
            auto_game_track: _,
            game_label: _,
            game_sync_offset_ms: _,
            game_exe: _,
            default_names: _,
        } = &before.audio;
        let restarts: [fn(&mut AudioSettings); 16] = [
            |audio| audio.codec = AudioCodec::Opus,
            |audio| audio.bitrate_kbps += 1,
            |audio| audio.record_full_mix ^= true,
            |audio| audio.output_device_id = Some("speakers".into()),
            |audio| audio.full_mix_sync_offset_ms = 1,
            |audio| audio.desktop_in_full_mix ^= true,
            |audio| audio.desktop_excludes_palaclips ^= true,
            |audio| audio.record_microphone ^= true,
            |audio| audio.microphone_device_id = Some("microphone".into()),
            |audio| audio.microphone_gain_db = 1.0,
            |audio| audio.microphone_sync_offset_ms = 1,
            |audio| audio.microphone_in_full_mix ^= true,
            |audio| audio.app_tracks[0].exe_name = "other.exe".into(),
            |audio| audio.auto_game_track ^= true,
            |audio| audio.game_sync_offset_ms = 1,
            |audio| audio.game_exe = Some("game.exe".into()),
        ];
        let names: [fn(&mut AudioSettings); 5] = [
            |audio| audio.full_mix_label = Some("Mix".into()),
            |audio| audio.microphone_label = Some("Voice".into()),
            |audio| audio.game_label = Some("Match".into()),
            |audio| audio.default_names.mix = "Full mix".into(),
            |audio| audio.app_tracks[0].label = "Friends".into(),
        ];
        let restarted = |change: fn(&mut AudioSettings)| {
            let mut after = before.clone();
            change(&mut after.audio);
            assert_ne!(before, after);
            needs_restart(&before, &after)
        };
        assert_eq!(restarts.map(restarted), [true; 16]);
        assert_eq!(names.map(restarted), [false; 5]);
    }

    #[test]
    fn neither_the_storage_nor_the_recording_restarts_the_replay() {
        let before = EngineConfig::default();
        let mut after = before.clone();
        after.storage.quota_gb = Some(500);
        after.record.include_replay ^= true;
        assert_ne!(before, after);
        assert!(!needs_restart(&before, &after));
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
        let mut elsewhere = on_disk.clone();
        elsewhere.replay.disk_dir = Some("D:\\Buffer".into());
        assert!(needs_restart(&on_disk, &elsewhere));
        let mut in_memory = elsewhere.clone();
        in_memory.replay.storage = ReplayStorage::Ram;
        assert!(!needs_restart(&old, &in_memory), "no segment to move");
    }
}

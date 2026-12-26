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
    use crate::config::{CaptureTarget, ReplayStorage};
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

use palaclips_engine::config::EngineConfig;

use crate::i18n::{Language, text};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QualityTab {
    #[default]
    Replay,
    Recording,
    Common,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKey {
    Left,
    Right,
    Home,
    End,
}

impl QualityTab {
    pub const ALL: [Self; 3] = [Self::Replay, Self::Recording, Self::Common];

    pub fn after(self, key: TabKey) -> Self {
        let last = Self::ALL.len() - 1;
        let index = self as usize;
        Self::ALL[match key {
            TabKey::Left => index.checked_sub(1).unwrap_or(last),
            TabKey::Right => (index + 1) % Self::ALL.len(),
            TabKey::Home => 0,
            TabKey::End => last,
        }]
    }

    fn name_key(self) -> &'static str {
        match self {
            Self::Replay => "settings.replay.replayPart",
            Self::Recording => "settings.replay.recordingPart",
            Self::Common => "settings.replay.commonPart",
        }
    }

    pub fn name(self, language: Language) -> String {
        text(language, self.name_key())
    }

    // A dot marks a change that waits: a screen reader says it.
    pub fn label(self, language: Language, waits: bool) -> String {
        let name = self.name(language);
        if !waits {
            return name;
        }
        let unapplied = text(language, "settings.replay.unapplied");
        format!("{name}, {unapplied}")
    }

    fn changed(self, saved: &EngineConfig, draft: &EngineConfig) -> bool {
        let (video, next) = (&saved.video, &draft.video);
        match self {
            Self::Replay => {
                saved.replay.duration_secs != draft.replay.duration_secs
                    || saved.replay.after_secs != draft.replay.after_secs
                    || saved.replay.storage != draft.replay.storage
                    || saved.replay.disk_dir != draft.replay.disk_dir
                    || video.codec != next.codec
                    || video.quality != next.quality
                    || video.bitrate_kbps != next.bitrate_kbps
                    || video.fps != next.fps
                    || video.resolution != next.resolution
            }
            Self::Recording => saved.record.video != draft.record.video,
            Self::Common => {
                video.encoder != next.encoder
                    || video.keyframe_interval_secs != next.keyframe_interval_secs
                    || video.gpu_priority != next.gpu_priority
                    || saved.audio.codec != draft.audio.codec
                    || saved.audio.bitrate_kbps != draft.audio.bitrate_kbps
            }
        }
    }
}

pub fn changed_tabs(saved: &EngineConfig, draft: &EngineConfig) -> Vec<QualityTab> {
    QualityTab::ALL
        .into_iter()
        .filter(|tab| tab.changed(saved, draft))
        .collect()
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::{AudioCodec, GpuPriority, RecordVideo};

    use super::*;

    fn changed(change: impl Fn(&mut EngineConfig)) -> Vec<QualityTab> {
        let saved = EngineConfig::default();
        let mut draft = saved.clone();
        change(&mut draft);
        changed_tabs(&saved, &draft)
    }

    #[test]
    fn only_the_tab_holding_a_change_is_marked() {
        assert!(changed(|_| {}).is_empty());
        assert_eq!(
            changed(|config| config.replay.after_secs += 10),
            [QualityTab::Replay]
        );
        assert_eq!(
            changed(|config| config.replay.disk_dir = Some("D:\\Buffer".into())),
            [QualityTab::Replay]
        );
        assert_eq!(
            changed(|config| {
                config.record.video = Some(RecordVideo::from_video(&config.video));
            }),
            [QualityTab::Recording]
        );
        assert_eq!(
            changed(|config| config.video.gpu_priority = GpuPriority::Capture),
            [QualityTab::Common]
        );
        assert_eq!(
            changed(|config| config.audio.codec = AudioCodec::Opus),
            [QualityTab::Common]
        );
        assert_eq!(
            changed(|config| config.audio.bitrate_kbps = 320),
            [QualityTab::Common]
        );
    }

    #[test]
    fn a_tab_whose_change_waits_says_it() {
        let label = |waits| QualityTab::Common.label(Language::En, waits);
        assert_eq!(label(false), "Shared");
        assert_eq!(label(true), "Shared, unapplied changes");
    }

    #[test]
    fn settings_outside_the_page_mark_no_tab() {
        assert!(changed(|config| config.replay.arm_on_startup ^= true).is_empty());
    }

    #[test]
    fn arrows_wrap_and_home_end_jump() {
        use QualityTab::{Common, Recording, Replay};
        for (tab, key, next) in [
            (Replay, TabKey::Right, Recording),
            (Common, TabKey::Right, Replay),
            (Replay, TabKey::Left, Common),
            (Common, TabKey::Left, Recording),
            (Recording, TabKey::Home, Replay),
            (Recording, TabKey::End, Common),
        ] {
            assert_eq!(tab.after(key), next, "{tab:?} {key:?}");
        }
    }
}

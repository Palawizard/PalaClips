use palaclips_engine::config::{EngineConfig, RecordVideo};

use crate::i18n::{Language, text};
use crate::view::format::joined;
use crate::view::settings::quality::setting::tab_differs;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QualityTab {
    #[default]
    Replay,
    Recording,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKey {
    Left,
    Right,
    Home,
    End,
}

impl QualityTab {
    pub const ALL: [Self; 2] = [Self::Replay, Self::Recording];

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
        joined(language, &[name, unapplied])
    }

    // The engine keeps the video of the replay and the one of the recordings in two forms.
    pub fn video(self, config: &EngineConfig) -> RecordVideo {
        match self {
            Self::Replay => RecordVideo::from_video(&config.video),
            Self::Recording => RecordVideo::from_video(&config.record_video()),
        }
    }

    pub fn change_video(self, config: &mut EngineConfig, video: RecordVideo) {
        match self {
            Self::Replay => config.video = video.over(&config.video),
            Self::Recording => config.record.video = Some(video),
        }
    }
}

pub fn changed_tabs(saved: &EngineConfig, draft: &EngineConfig) -> Vec<QualityTab> {
    QualityTab::ALL
        .into_iter()
        .filter(|tab| tab_differs(*tab, saved, draft))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_whose_change_waits_says_it() {
        let label = |language, waits| QualityTab::Recording.label(language, waits);
        assert_eq!(label(Language::En, false), "Recording");
        assert_eq!(label(Language::En, true), "Recording, unapplied changes");
        assert_eq!(label(Language::ZhCn, true), "录屏，有未应用的更改");
    }

    #[test]
    fn a_change_of_the_recording_leaves_the_replay_alone() {
        let mut config = EngineConfig::default();
        let slower = RecordVideo {
            fps: 30,
            ..QualityTab::Recording.video(&config)
        };
        QualityTab::Recording.change_video(&mut config, slower);
        assert_eq!(config.video, EngineConfig::default().video);
        assert_eq!(QualityTab::Recording.video(&config).fps, 30);
        QualityTab::Replay.change_video(&mut config, RecordVideo { fps: 120, ..slower });
        assert_eq!((config.video.fps, config.record_video().fps), (120, 30));
    }

    #[test]
    fn arrows_wrap_and_home_end_jump() {
        use QualityTab::{Recording, Replay};
        for (tab, key, next) in [
            (Replay, TabKey::Right, Recording),
            (Recording, TabKey::Right, Replay),
            (Replay, TabKey::Left, Recording),
            (Recording, TabKey::Left, Replay),
            (Recording, TabKey::Home, Replay),
            (Replay, TabKey::End, Recording),
        ] {
            assert_eq!(tab.after(key), next, "{tab:?} {key:?}");
        }
    }
}

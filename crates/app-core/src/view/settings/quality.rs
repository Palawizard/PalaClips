use palaclips_engine::EngineConfig;
use palaclips_engine::config::RecordVideo;
use palaclips_engine::engine::ReplayEstimate;

use self::encoders::Encoders;
use crate::i18n::{Language, phrase, text};
use crate::view::quality_tabs::QualityTab;

pub mod encoders;
pub mod questions;
pub mod sizes;

const MOST_HEIGHT: u32 = 4320;

// What a tab is drawn from.
#[derive(Debug)]
pub struct Facts<'a> {
    pub language: Language,
    pub config: &'a EngineConfig,
    pub replay: Option<&'a ReplayEstimate>,
    pub recording: Option<&'a ReplayEstimate>,
    pub encoders: &'a Encoders,
    pub free_memory: Option<u64>,
}

impl Facts<'_> {
    fn text(&self, key: &str) -> String {
        text(self.language, key)
    }

    fn unit(&self, key: &str, value: impl ToString) -> String {
        phrase(self.language, key, &[("value", value.to_string().into())])
    }

    fn duration(&self, seconds: u32) -> String {
        duration(self.language, seconds)
    }
}

pub fn duration(language: Language, seconds: u32) -> String {
    let (minutes, rest) = (seconds / 60, seconds % 60);
    let key = match (minutes, rest) {
        (0, _) => "units.seconds",
        (_, 0) => "units.minutes",
        _ => "units.minutesSeconds",
    };
    let value = if minutes == 0 { rest } else { minutes };
    let params = [
        ("value", value.to_string().into()),
        ("minutes", minutes.to_string().into()),
        ("seconds", rest.to_string().into()),
    ];
    phrase(language, key, &params)
}

// Nothing is measured yet, or the captured window is closed: every height may be asked.
pub fn source_height(estimate: Option<&ReplayEstimate>) -> u32 {
    estimate.map_or(MOST_HEIGHT, |estimate| estimate.source_height)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Replay,
    Recording,
}

impl Scope {
    pub fn of(tab: QualityTab) -> Self {
        match tab {
            QualityTab::Replay | QualityTab::Common => Self::Replay,
            QualityTab::Recording => Self::Recording,
        }
    }

    pub fn video(self, config: &EngineConfig) -> RecordVideo {
        match self {
            Self::Replay => RecordVideo::from_video(&config.video),
            Self::Recording => RecordVideo::from_video(&config.record_video()),
        }
    }

    pub fn change(self, config: &mut EngineConfig, video: RecordVideo) {
        match self {
            Self::Replay => config.video = video.over(&config.video),
            Self::Recording => config.record.video = Some(video),
        }
    }
}

pub fn follow_the_replay(config: &mut EngineConfig, follows: bool) {
    let own = RecordVideo::from_video(&config.video);
    config.record.video = (!follows).then_some(own);
}

#[cfg(test)]
mod tests;

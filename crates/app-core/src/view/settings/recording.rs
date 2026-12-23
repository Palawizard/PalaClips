use std::ops::RangeInclusive;

use palaclips_engine::EngineConfig;
use palaclips_engine::config::{RecordSplit, SPLIT_MEGABYTES, SPLIT_MINUTES};

const FIRST_MINUTES: u32 = 30;
const FIRST_MEGABYTES: u32 = 4_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitKind {
    Never,
    Duration,
    Size,
}

impl SplitKind {
    pub const ALL: [Self; 3] = [Self::Never, Self::Duration, Self::Size];

    pub fn of(split: RecordSplit) -> Self {
        match split {
            RecordSplit::Never => Self::Never,
            RecordSplit::Duration { .. } => Self::Duration,
            RecordSplit::Size { .. } => Self::Size,
        }
    }

    pub fn name_key(self) -> &'static str {
        match self {
            Self::Never => "settings.recording.splits.never",
            Self::Duration => "settings.recording.splits.duration",
            Self::Size => "settings.recording.splits.size",
        }
    }

    // The amount already chosen is not lost by choosing the same kind again.
    pub fn chosen_after(self, split: RecordSplit) -> RecordSplit {
        if self == Self::of(split) {
            return split;
        }
        match self {
            Self::Never => RecordSplit::Never,
            Self::Duration => RecordSplit::Duration {
                minutes: FIRST_MINUTES,
            },
            Self::Size => RecordSplit::Size {
                megabytes: FIRST_MEGABYTES,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitAmount {
    pub value: u32,
    pub range: RangeInclusive<u32>,
    pub label_key: &'static str,
    pub unit_key: &'static str,
}

pub fn split_amount(split: RecordSplit) -> Option<SplitAmount> {
    match split {
        RecordSplit::Never => None,
        RecordSplit::Duration { minutes } => Some(SplitAmount {
            value: minutes,
            range: SPLIT_MINUTES,
            label_key: "settings.recording.splitMinutes",
            unit_key: "units.minUnit",
        }),
        RecordSplit::Size { megabytes } => Some(SplitAmount {
            value: megabytes,
            range: SPLIT_MEGABYTES,
            label_key: "settings.recording.splitMegabytes",
            unit_key: "units.mbUnit",
        }),
    }
}

pub fn with_split_amount(split: RecordSplit, amount: u32) -> RecordSplit {
    match split {
        RecordSplit::Never => split,
        RecordSplit::Duration { .. } => RecordSplit::Duration { minutes: amount },
        RecordSplit::Size { .. } => RecordSplit::Size { megabytes: amount },
    }
}

pub fn replay_help_key(config: &EngineConfig) -> Option<&'static str> {
    (config.record.include_replay && config.records_separately())
        .then_some("settings.recording.includeReplaySeparate")
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::RecordVideo;

    use super::*;

    const EIGHT_MINUTES: RecordSplit = RecordSplit::Duration { minutes: 8 };

    #[test]
    fn a_new_kind_of_split_starts_with_an_amount_the_engine_accepts() {
        for kind in SplitKind::ALL {
            let split = kind.chosen_after(RecordSplit::Never);
            assert_eq!(SplitKind::of(split), kind);
            let mut config = EngineConfig::default();
            config.record.split = split;
            assert!(config.validate().is_ok(), "{split:?}");
        }
    }

    #[test]
    fn choosing_the_same_kind_again_keeps_the_amount() {
        assert_eq!(
            SplitKind::Duration.chosen_after(EIGHT_MINUTES),
            EIGHT_MINUTES
        );
        assert_eq!(
            SplitKind::Size.chosen_after(EIGHT_MINUTES),
            RecordSplit::Size { megabytes: 4_000 }
        );
    }

    #[test]
    fn every_split_but_never_has_an_amount_that_can_change() {
        assert_eq!(split_amount(RecordSplit::Never), None);
        assert_eq!(with_split_amount(RecordSplit::Never, 5), RecordSplit::Never);
        for split in [EIGHT_MINUTES, RecordSplit::Size { megabytes: 700 }] {
            let amount = split_amount(split).expect("amount");
            assert!(amount.range.contains(&amount.value));
            let changed = with_split_amount(split, amount.value + 1);
            assert_eq!(SplitKind::of(changed), SplitKind::of(split));
            let changed = split_amount(changed).expect("amount");
            assert_eq!(changed.value, amount.value + 1);
        }
    }

    #[test]
    fn the_replay_is_said_to_be_apart_only_when_it_is() {
        let mut config = EngineConfig::default();
        config.record.include_replay = true;
        assert_eq!(replay_help_key(&config), None);
        let mut video = RecordVideo::from_video(&config.video);
        config.record.video = Some(video);
        assert_eq!(replay_help_key(&config), None, "the same quality");
        video.fps = 30;
        config.record.video = Some(video);
        assert!(replay_help_key(&config).is_some());
        config.record.include_replay = false;
        assert_eq!(replay_help_key(&config), None);
    }
}

use palaclips_engine::EngineConfig;

use crate::view::quality_tabs::QualityTab;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Length,
    After,
    Buffer,
    Codec,
    Quality,
    Rate,
    Resolution,
    Encoder,
    Keyframes,
    Priority,
    Sound,
    SoundRate,
}

const OF_THE_REPLAY: [Setting; 4] = [
    Setting::Length,
    Setting::Quality,
    Setting::Rate,
    Setting::Resolution,
];
const OF_A_RECORDING: [Setting; 3] = [Setting::Quality, Setting::Rate, Setting::Resolution];
const ADVANCED_OF_THE_REPLAY: [Setting; 3] = [Setting::After, Setting::Buffer, Setting::Codec];
const ADVANCED_OF_A_RECORDING: [Setting; 1] = [Setting::Codec];

impl Setting {
    // The same for the replay and for the recordings, whatever the tab.
    pub(super) const SHARED: [Self; 5] = [
        Self::Encoder,
        Self::Keyframes,
        Self::Priority,
        Self::Sound,
        Self::SoundRate,
    ];

    pub(super) fn easy(tab: QualityTab, config: &EngineConfig) -> &'static [Self] {
        match tab {
            QualityTab::Replay => &OF_THE_REPLAY,
            QualityTab::Recording if config.record.video.is_none() => &[],
            QualityTab::Recording => &OF_A_RECORDING,
        }
    }

    pub(super) fn advanced(tab: QualityTab, config: &EngineConfig) -> &'static [Self] {
        match tab {
            QualityTab::Replay => &ADVANCED_OF_THE_REPLAY,
            QualityTab::Recording if config.record.video.is_none() => &[],
            QualityTab::Recording => &ADVANCED_OF_A_RECORDING,
        }
    }

    pub(super) fn differs(self, tab: QualityTab, one: &EngineConfig, other: &EngineConfig) -> bool {
        let (video, other_video) = (tab.video(one), tab.video(other));
        let (replay, other_replay) = (&one.replay, &other.replay);
        match self {
            Self::Length => replay.duration_secs != other_replay.duration_secs,
            Self::After => replay.after_secs != other_replay.after_secs,
            Self::Buffer => {
                (replay.storage, &replay.disk_dir) != (other_replay.storage, &other_replay.disk_dir)
            }
            Self::Codec => video.codec != other_video.codec,
            Self::Quality => {
                (video.quality, video.bitrate_kbps)
                    != (other_video.quality, other_video.bitrate_kbps)
            }
            Self::Rate => video.fps != other_video.fps,
            Self::Resolution => video.resolution != other_video.resolution,
            Self::Encoder => one.video.encoder != other.video.encoder,
            Self::Keyframes => {
                one.video.keyframe_interval_secs != other.video.keyframe_interval_secs
            }
            Self::Priority => one.video.gpu_priority != other.video.gpu_priority,
            Self::Sound => one.audio.codec != other.audio.codec,
            Self::SoundRate => one.audio.bitrate_kbps != other.audio.bitrate_kbps,
        }
    }
}

pub(crate) fn tab_differs(tab: QualityTab, one: &EngineConfig, other: &EngineConfig) -> bool {
    let own = match tab {
        QualityTab::Replay => OF_THE_REPLAY
            .into_iter()
            .chain(ADVANCED_OF_THE_REPLAY)
            .any(|setting| setting.differs(tab, one, other)),
        QualityTab::Recording => one.record != other.record,
    };
    own || Setting::SHARED
        .into_iter()
        .any(|setting| setting.differs(tab, one, other))
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::{
        AudioCodec, EncoderChoice, GpuPriority, OutputResolution, RecordSplit, RecordVideo,
        ReplaySettings, ReplayStorage, VideoCodec, VideoQuality, VideoSettings,
    };

    use super::*;
    use crate::view::quality_tabs::QualityTab::{Recording, Replay};
    use crate::view::quality_tabs::changed_tabs;

    type Change = fn(&mut EngineConfig);

    fn changed(change: impl Fn(&mut EngineConfig)) -> Vec<QualityTab> {
        let saved = EngineConfig::default();
        let mut draft = saved.clone();
        change(&mut draft);
        assert_ne!(saved, draft);
        changed_tabs(&saved, &draft)
    }

    // A field added to the engine does not build here until a tab shows it, or another page does.
    #[test]
    fn every_field_of_the_replay_and_of_the_video_marks_the_tabs_that_ask_for_it() {
        let config = EngineConfig::default();
        let ReplaySettings {
            arm_on_startup: _,
            duration_secs: _,
            after_secs: _,
            storage: _,
            disk_dir: _,
        } = config.replay;
        let VideoSettings {
            fps: _,
            resolution: _,
            codec: _,
            encoder: _,
            quality: _,
            bitrate_kbps: _,
            keyframe_interval_secs: _,
            capture_cursor: _,
            draw_border: _,
            gpu_priority: _,
        } = config.video;
        let of_the_replay: [Change; 9] = [
            |config| config.replay.duration_secs += 10,
            |config| config.replay.after_secs += 10,
            |config| config.replay.storage = ReplayStorage::Disk,
            |config| config.replay.disk_dir = Some("D:\\Buffer".into()),
            |config| config.video.fps = 30,
            |config| config.video.resolution = OutputResolution::Height { height: 720 },
            |config| config.video.codec = VideoCodec::Av1,
            |config| config.video.quality = VideoQuality::Light,
            |config| config.video.bitrate_kbps += 1_000,
        ];
        for (place, change) in of_the_replay.into_iter().enumerate() {
            assert_eq!(changed(change), [Replay], "{place}");
        }
        let of_both: [Change; 5] = [
            |config| config.video.encoder = EncoderChoice::Cpu,
            |config| config.video.keyframe_interval_secs = 4.0,
            |config| config.video.gpu_priority = GpuPriority::Capture,
            |config| config.audio.codec = AudioCodec::Opus,
            |config| config.audio.bitrate_kbps = 320,
        ];
        for (place, change) in of_both.into_iter().enumerate() {
            assert_eq!(changed(change), [Replay, Recording], "{place}");
        }
        let elsewhere: [Change; 3] = [
            |config| config.replay.arm_on_startup ^= true,
            |config| config.video.capture_cursor ^= true,
            |config| config.video.draw_border ^= true,
        ];
        for (place, change) in elsewhere.into_iter().enumerate() {
            assert!(changed(change).is_empty(), "{place}");
        }
    }

    #[test]
    fn every_setting_of_the_recordings_marks_their_tab_alone() {
        let changes: [Change; 3] = [
            |config| config.record.include_replay ^= true,
            |config| config.record.split = RecordSplit::Size { megabytes: 700 },
            |config| config.record.video = Some(RecordVideo::from_video(&config.video)),
        ];
        for (place, change) in changes.into_iter().enumerate() {
            assert_eq!(changed(change), [Recording], "{place}");
        }
    }
}

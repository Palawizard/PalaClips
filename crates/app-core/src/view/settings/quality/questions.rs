use std::ops::RangeInclusive;

use palaclips_engine::EngineConfig;
use palaclips_engine::config::{
    AudioCodec, EncoderChoice, GpuPriority, MAX_AFTER_SECS, OutputResolution, RecordVideo,
    ReplayStorage, VideoCodec, VideoQuality,
};
use palaclips_engine::engine::{ReplayEstimate, needs_restart};

use super::encoders::{Beside, Encoders};
use super::setting::Setting;
use super::sizes::mbps_text;
use super::{Facts, MOST_HEIGHT, source_height};
use crate::i18n::phrase;
use crate::view::choices::{Offer, named, with_current};
use crate::view::format::{UNKNOWN, dimensions, enumerated, number, unbroken};
use crate::view::quality_tabs::QualityTab;

const DURATIONS: [u32; 16] = [
    5, 10, 15, 30, 45, 60, 90, 120, 180, 300, 600, 900, 1200, 1800, 2700, 3600,
];
const AFTERS: [u32; 6] = [0, 10, 30, 60, 300, 600];
const RATES: [u32; 6] = [30, 60, 120, 144, 165, 240];
const HEIGHTS: [u32; 4] = [720, 1080, 1440, 2160];
const KEYFRAMES: [f32; 4] = [0.5, 1.0, 2.0, 4.0];
const SOUND_RATES: [u32; 7] = [64, 96, 128, 160, 192, 256, 320];
const FREE_RATES: RangeInclusive<u32> = 10..=240;
const FREE_MBPS: RangeInclusive<u32> = 1..=200;
const FIRST_FREE_AFTER: u32 = 20;
const FIRST_FREE_RATE: u32 = 50;
const FIRST_FREE_HEIGHT: u32 = 900;
const FIRST_FREE_HEIGHT_OF_A_SMALL_SOURCE: u32 = 480;
const LEAST_HEIGHT: u32 = 360;

const STORAGES: [ReplayStorage; 2] = [ReplayStorage::Ram, ReplayStorage::Disk];
const PRIORITIES: [GpuPriority; 2] = [GpuPriority::Game, GpuPriority::Capture];
const QUALITIES: [VideoQuality; 4] = [
    VideoQuality::Quality,
    VideoQuality::Balanced,
    VideoQuality::Light,
    VideoQuality::Custom,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    Duration(u32),
    After(u32),
    Storage(ReplayStorage),
    Codec(QualityTab, VideoCodec),
    Quality(VideoQuality),
    Mbps(u32),
    Rate(u32),
    Resolution(OutputResolution),
    Encoder(EncoderChoice),
    Keyframes(f32),
    Priority(GpuPriority),
    Sound(AudioCodec),
    SoundRate(u32),
}

impl Answer {
    fn height(height: u32) -> Self {
        Self::Resolution(OutputResolution::Height { height })
    }

    pub fn apply(
        self,
        config: &mut EngineConfig,
        encoders: &mut Encoders,
        tab: QualityTab,
        source: u32,
    ) {
        let video = tab.video(config);
        let mut change = |video: RecordVideo| tab.change_video(config, video);
        match self {
            Self::Codec(target, codec) => target.change_video(
                config,
                RecordVideo {
                    codec,
                    ..target.video(config)
                },
            ),
            Self::Quality(quality) => change(RecordVideo { quality, ..video }),
            Self::Mbps(mbps) => change(RecordVideo {
                bitrate_kbps: mbps * 1_000,
                ..video
            }),
            Self::Rate(fps) => change(RecordVideo { fps, ..video }),
            Self::Resolution(resolution) => change(RecordVideo {
                resolution,
                ..video
            }),
            Self::Duration(seconds) => config.replay.duration_secs = seconds,
            Self::After(seconds) => config.replay.after_secs = seconds,
            Self::Storage(storage) => config.replay.storage = storage,
            Self::Encoder(choice) => encoders.choose(config, choice, source),
            Self::Keyframes(seconds) => config.video.keyframe_interval_secs = seconds,
            Self::Priority(priority) => config.video.gpu_priority = priority,
            Self::Sound(codec) => config.audio.codec = codec,
            Self::SoundRate(kbps) => config.audio.bitrate_kbps = kbps,
        }
    }
}

// A number that is typed beside the choices.
#[derive(Debug, Clone)]
pub struct Amount {
    pub label: String,
    pub unit: String,
    pub value: u32,
    pub range: RangeInclusive<u32>,
    pub answer: fn(u32) -> Answer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Help {
    pub text: String,
    pub warns: bool,
}

impl From<String> for Help {
    fn from(text: String) -> Self {
        Self { text, warns: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    List,
    SideBySide,
}

#[derive(Debug, Clone)]
pub struct Question {
    pub label: String,
    // The same question is asked for the replay and for the recordings: a screen reader says which.
    pub name: String,
    pub help: Help,
    pub look: Look,
    pub offers: Vec<Offer<Answer>>,
    pub chosen: Answer,
    pub amount: Option<Amount>,
    // Of the replay kept on disk.
    pub folder: Option<String>,
    // Another answer restarts a replay that is armed.
    pub restarts: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Questions {
    pub easy: Vec<Question>,
    // Folded, those of the tab and those that count for both.
    pub advanced: Vec<Question>,
    pub shared: Vec<Question>,
}

impl Questions {
    // The mark is explained once, before the first setting that has it.
    pub fn the_first_ones_restart(&self) -> bool {
        self.easy.iter().any(|question| question.restarts)
    }
}

impl Question {
    fn new(label: String, look: Look, offers: Vec<Offer<Answer>>, chosen: Answer) -> Self {
        Self {
            name: label.clone(),
            label,
            help: Help::default(),
            look,
            offers,
            chosen,
            amount: None,
            folder: None,
            restarts: false,
        }
    }

    fn with_help(self, help: impl Into<Help>) -> Self {
        Self {
            help: help.into(),
            ..self
        }
    }

    fn with_amount(self, amount: Option<Amount>) -> Self {
        Self { amount, ..self }
    }
}

fn listed<T: Copy>(
    values: Vec<T>,
    answer: fn(T) -> Answer,
    name: impl Fn(T) -> String,
) -> Vec<Offer<Answer>> {
    let offer = |value| Offer::new(answer(value), name(value));
    values.into_iter().map(offer).collect()
}

fn answers<T>(offers: Vec<Offer<T>>, answer: impl Fn(T) -> Answer) -> Vec<Offer<Answer>> {
    let offers = offers.into_iter().map(|offer| Offer {
        value: answer(offer.value),
        text: offer.text,
        disabled: offer.disabled,
    });
    offers.collect()
}

fn free_heights(source: u32) -> RangeInclusive<u32> {
    LEAST_HEIGHT..=source.clamp(LEAST_HEIGHT, MOST_HEIGHT)
}

fn first_free_height(source: u32) -> u32 {
    if source > FIRST_FREE_HEIGHT {
        return FIRST_FREE_HEIGHT;
    }
    FIRST_FREE_HEIGHT_OF_A_SMALL_SOURCE.min(*free_heights(source).end())
}

impl Facts<'_> {
    pub fn questions(&self, tab: QualityTab) -> Questions {
        let ask = |settings: &[Setting]| {
            let questions = settings.iter().map(|setting| self.question(*setting, tab));
            questions.collect()
        };
        Questions {
            easy: ask(Setting::easy(tab, self.config)),
            advanced: ask(Setting::advanced(tab)),
            shared: ask(&Setting::SHARED),
        }
    }

    // What the folded settings hide, once they are no longer as they came.
    pub fn changed_when_folded(&self, tab: QualityTab) -> Option<String> {
        let default = EngineConfig::default();
        let folded = Setting::advanced(tab).iter();
        let changed: Vec<String> = folded
            .chain(&Setting::SHARED)
            .filter(|setting| match setting {
                // The folder of a replay kept in memory is not shown.
                Setting::Buffer => self.config.replay.storage != default.replay.storage,
                _ => setting.differs(tab, self.config, &default),
            })
            .map(|setting| self.question(*setting, tab).label)
            .collect();
        let params = [("settings", enumerated(self.language, &changed).into())];
        (!changed.is_empty())
            .then(|| phrase(self.language, "settings.replay.advancedChanged", &params))
    }

    fn question(&self, setting: Setting, tab: QualityTab) -> Question {
        let video = tab.video(self.config);
        let question = match setting {
            Setting::Length => self.length(),
            Setting::After => self.after(),
            Setting::Buffer => self.buffer(),
            Setting::Codec => self.codec(tab),
            Setting::Quality => self.named_after(self.quality(&video, tab), tab),
            Setting::Rate => self.named_after(self.rate(&video), tab),
            Setting::Resolution => self.named_after(self.resolution(&video), tab),
            Setting::Encoder => self.encoder(),
            Setting::Keyframes => self.keyframes(),
            Setting::Priority => self.priority(),
            Setting::Sound => self.sound(),
            Setting::SoundRate => self.sound_rate(),
        };
        Question {
            restarts: self.restarts(&question, tab),
            ..question
        }
    }

    // The engine is asked, so that no list of these settings can grow old.
    fn restarts(&self, question: &Question, tab: QualityTab) -> bool {
        question.offers.iter().any(|offer| {
            let mut answered = self.config.clone();
            let source = source_height(self.replay);
            let answer = offer.value;
            answer.apply(&mut answered, &mut Encoders::default(), tab, source);
            needs_restart(self.config, &answered)
        })
    }

    fn length(&self) -> Question {
        let current = self.config.replay.duration_secs;
        let lengths = with_current(&DURATIONS, current);
        let lengths = listed(lengths, Answer::Duration, |seconds| self.duration(seconds));
        let label = self.text("settings.replay.duration");
        Question::new(label, Look::List, lengths, Answer::Duration(current))
    }

    fn after(&self) -> Question {
        let current = self.config.replay.after_secs;
        let free = !AFTERS.contains(&current);
        let mut afters = listed(AFTERS.to_vec(), Answer::After, |seconds| match seconds {
            0 => self.text("settings.replay.afterNone"),
            _ => self.duration(seconds),
        });
        let first = if free { current } else { FIRST_FREE_AFTER };
        let name = self.text("settings.replay.free");
        afters.push(Offer::new(Answer::After(first), name));
        let label = self.text("settings.replay.after");
        Question::new(label, Look::List, afters, Answer::After(current))
            .with_help(self.text("settings.replay.afterHelp"))
            .with_amount(free.then(|| Amount {
                label: self.text("settings.replay.afterFree"),
                unit: self.text("units.secUnit"),
                value: current,
                range: 0..=MAX_AFTER_SECS,
                answer: Answer::After,
            }))
    }

    fn buffer(&self) -> Question {
        let storages = named(self.language, &STORAGES, |storage| match storage {
            ReplayStorage::Ram => "settings.replay.ram",
            ReplayStorage::Disk => "settings.replay.disk",
        });
        let label = self.text("settings.replay.buffer");
        let storages = answers(storages, Answer::Storage);
        let chosen = Answer::Storage(self.config.replay.storage);
        let asked = Question::new(label, Look::SideBySide, storages, chosen)
            .with_help(self.text("settings.replay.bufferHelp"));
        Question {
            folder: self.buffer_folder(),
            ..asked
        }
    }

    fn buffer_folder(&self) -> Option<String> {
        let replay = &self.config.replay;
        let folder = (replay.storage == ReplayStorage::Disk).then(|| replay.disk_folder())?;
        Some(folder.map_or_else(
            |_| UNKNOWN.to_owned(),
            |folder| folder.to_string_lossy().into_owned(),
        ))
    }

    fn named_after(&self, question: Question, tab: QualityTab) -> Question {
        let named = |setting: String| match tab {
            QualityTab::Replay => setting,
            QualityTab::Recording => phrase(
                self.language,
                "settings.replay.forRecording",
                &[("setting", setting.into())],
            ),
        };
        Question {
            name: named(question.name),
            amount: question.amount.map(|amount| Amount {
                label: named(amount.label),
                ..amount
            }),
            ..question
        }
    }

    pub fn hardware_questions(&self) -> Questions {
        let mut questions = vec![
            self.question(Setting::Encoder, QualityTab::Replay),
            self.question(Setting::Codec, QualityTab::Replay),
        ];
        if self.config.record.video.is_some() {
            questions.push(self.question(Setting::Codec, QualityTab::Recording));
        }
        Questions {
            easy: questions,
            ..Questions::default()
        }
    }

    fn codec(&self, scope: QualityTab) -> Question {
        let video = scope.video(self.config);
        let encoder = self.config.video.encoder;
        let other = self.config.record.video.map(|recording| match scope {
            QualityTab::Replay => Beside::Recording(recording.codec),
            QualityTab::Recording => Beside::Replay(self.config.video.codec),
        });
        let codecs = self.encoders.codecs(self.language, encoder, other);
        let help = self
            .encoders
            .codec_help(self.language, encoder, video.codec, other);
        let label = self.text(match scope {
            QualityTab::Replay if self.config.record.video.is_none() => "settings.replay.codec",
            QualityTab::Replay => "settings.hardware.replayCodec",
            QualityTab::Recording => "settings.hardware.recordCodec",
        });
        let codecs = answers(codecs, |codec| Answer::Codec(scope, codec));
        Question::new(
            label,
            Look::SideBySide,
            codecs,
            Answer::Codec(scope, video.codec),
        )
        .with_help(help.unwrap_or_default())
    }

    fn quality(&self, video: &RecordVideo, tab: QualityTab) -> Question {
        let qualities = named(self.language, &QUALITIES, |quality| match quality {
            VideoQuality::Quality => "settings.replay.qualities.quality",
            VideoQuality::Balanced => "settings.replay.qualities.balanced",
            VideoQuality::Light => "settings.replay.qualities.light",
            VideoQuality::Custom => "settings.replay.qualities.custom",
        });
        let estimate = match tab {
            QualityTab::Replay => self.replay,
            QualityTab::Recording => self.recording,
        };
        let help = estimate.map(|estimate| self.bitrates(video, estimate));
        let label = self.text("settings.replay.quality");
        let qualities = answers(qualities, Answer::Quality);
        let chosen = Answer::Quality(video.quality);
        let free = video.quality == VideoQuality::Custom;
        Question::new(label, Look::SideBySide, qualities, chosen)
            .with_help(help.unwrap_or_default())
            .with_amount(free.then(|| Amount {
                label: self.text("settings.replay.bitrate"),
                unit: self.text("units.mbpsUnit"),
                value: (video.bitrate_kbps + 500) / 1_000,
                range: FREE_MBPS,
                answer: Answer::Mbps,
            }))
    }

    // What each quality gives, at the size and the rate that are chosen.
    fn bitrates(&self, video: &RecordVideo, estimate: &ReplayEstimate) -> String {
        let (width, height) = (estimate.width, estimate.height);
        let settings = video.over(&self.config.video);
        let bitrate = |quality| {
            let kbps = settings.preset_kbps(quality, width, height);
            unbroken(&mbps_text(self.language, kbps)).into()
        };
        let params = [
            ("size", dimensions(width, height).into()),
            ("fps", unbroken(&self.unit("units.fps", video.fps)).into()),
            ("quality", bitrate(VideoQuality::Quality)),
            ("balanced", bitrate(VideoQuality::Balanced)),
            ("light", bitrate(VideoQuality::Light)),
        ];
        phrase(self.language, "settings.replay.qualityHelp", &params)
    }

    fn rate(&self, video: &RecordVideo) -> Question {
        let free = !RATES.contains(&video.fps);
        let mut rates = listed(RATES.to_vec(), Answer::Rate, |fps| {
            self.unit("units.fps", fps)
        });
        let first = if free { video.fps } else { FIRST_FREE_RATE };
        let name = self.text("settings.replay.free");
        rates.push(Offer::new(Answer::Rate(first), name));
        let label = self.text("settings.replay.fps");
        Question::new(label, Look::List, rates, Answer::Rate(video.fps)).with_amount(free.then(
            || Amount {
                label: self.text("settings.replay.fpsFree"),
                unit: self.text("units.fpsUnit"),
                value: video.fps,
                range: FREE_RATES,
                answer: Answer::Rate,
            },
        ))
    }

    fn resolution(&self, video: &RecordVideo) -> Question {
        let source = source_height(self.replay);
        let current = match video.resolution {
            OutputResolution::Native => None,
            OutputResolution::Height { height } => Some(height),
        };
        let free = current.filter(|height| !HEIGHTS.contains(height));
        let shown = |height: &u32| *height < source || current == Some(*height);
        let known = HEIGHTS.into_iter().filter(shown).collect();
        let known = listed(known, Answer::height, |height| {
            self.unit("units.height", height)
        });
        let native = Answer::Resolution(OutputResolution::Native);
        let first = Answer::height(free.unwrap_or_else(|| first_free_height(source)));
        let heights = [Offer::new(native, self.text("settings.replay.native"))]
            .into_iter()
            .chain(known)
            .chain([Offer::new(first, self.text("settings.replay.free"))])
            .collect();
        let label = self.text("settings.replay.resolution");
        let chosen = Answer::Resolution(video.resolution);
        Question::new(label, Look::List, heights, chosen).with_amount(free.map(|height| Amount {
            label: self.text("settings.replay.heightFree"),
            unit: self.text("units.heightUnit"),
            value: height,
            range: free_heights(source),
            answer: Answer::height,
        }))
    }

    fn encoder(&self) -> Question {
        let current = self.config.video.encoder;
        let choices = answers(
            self.encoders.choices(self.language, current),
            Answer::Encoder,
        );
        let help = self.encoders.help(self.language, current);
        let label = self.text("settings.replay.encoder");
        Question::new(label, Look::List, choices, Answer::Encoder(current))
            .with_help(help.unwrap_or_default())
    }

    fn keyframes(&self) -> Question {
        let current = self.config.video.keyframe_interval_secs;
        let intervals = with_current(&KEYFRAMES, current);
        let intervals = listed(intervals, Answer::Keyframes, |seconds| {
            let seconds = number(self.language, f64::from(seconds), 2);
            self.unit("units.seconds", seconds)
        });
        let label = self.text("settings.replay.keyframes");
        Question::new(label, Look::List, intervals, Answer::Keyframes(current))
            .with_help(self.text("settings.replay.keyframesHelp"))
    }

    fn priority(&self) -> Question {
        let priorities = named(self.language, &PRIORITIES, |priority| match priority {
            GpuPriority::Game => "settings.replay.gpuPriorities.game",
            GpuPriority::Capture => "settings.replay.gpuPriorities.capture",
        });
        let label = self.text("settings.replay.gpuPriority");
        let priorities = answers(priorities, Answer::Priority);
        let chosen = Answer::Priority(self.config.video.gpu_priority);
        Question::new(label, Look::SideBySide, priorities, chosen)
            .with_help(self.text("settings.replay.gpuPriorityHelp"))
    }

    fn sound(&self) -> Question {
        let codecs = listed(AudioCodec::ALL.to_vec(), Answer::Sound, |codec| {
            codec.label().to_owned()
        });
        let label = self.text("settings.replay.audioCodec");
        let chosen = Answer::Sound(self.config.audio.codec);
        Question::new(label, Look::SideBySide, codecs, chosen)
            .with_help(self.text("settings.replay.audioCodecHelp"))
    }

    fn sound_rate(&self) -> Question {
        let current = self.config.audio.bitrate_kbps;
        let rates = with_current(&SOUND_RATES, current);
        let rates = listed(rates, Answer::SoundRate, |kbps| {
            self.unit("units.kbps", kbps)
        });
        let label = self.text("settings.replay.audioBitrate");
        Question::new(label, Look::List, rates, Answer::SoundRate(current))
            .with_help(self.text("settings.replay.audioBitrateHelp"))
    }
}

#[cfg(test)]
mod tests;

use std::ops::RangeInclusive;

use palaclips_engine::EngineConfig;
use palaclips_engine::config::{
    AudioCodec, EncoderChoice, GpuPriority, MAX_AFTER_SECS, OutputResolution, RecordVideo,
    ReplayStorage, VideoCodec, VideoQuality,
};
use palaclips_engine::engine::ReplayEstimate;

use super::encoders::Encoders;
use super::sizes::mbps_text;
use super::{Facts, MOST_HEIGHT, Scope, source_height};
use crate::i18n::phrase;
use crate::view::choices::{Offer, named, with_current};
use crate::view::format::{UNKNOWN, dimensions, number, unbroken};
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
    Codec(VideoCodec),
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
        scope: Scope,
        source: u32,
    ) {
        let video = scope.video(config);
        let mut change = |video: RecordVideo| scope.change(config, video);
        match self {
            Self::Codec(codec) => change(RecordVideo { codec, ..video }),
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
    // Of the replay buffer on disk.
    pub folder: Option<String>,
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

fn answers<T>(offers: Vec<Offer<T>>, answer: fn(T) -> Answer) -> Vec<Offer<Answer>> {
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
    pub fn questions(&self, tab: QualityTab) -> Vec<Question> {
        match tab {
            QualityTab::Replay => {
                let replay = [self.length(), self.after(), self.buffer()];
                let video = self.video(Scope::Replay);
                replay.into_iter().chain(video).collect()
            }
            QualityTab::Recording if self.config.record.video.is_none() => Vec::new(),
            QualityTab::Recording => self.video(Scope::Recording).into(),
            QualityTab::Common => vec![
                self.encoder(),
                self.keyframes(),
                self.priority(),
                self.sound(),
                self.sound_rate(),
            ],
        }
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
        let afters = with_current(&AFTERS, current);
        let afters = listed(afters, Answer::After, |seconds| match seconds {
            0 => self.text("settings.replay.afterNone"),
            _ => self.duration(seconds),
        });
        let label = self.text("settings.replay.after");
        Question::new(label, Look::List, afters, Answer::After(current))
            .with_help(self.text("settings.replay.afterHelp"))
            .with_amount(Some(Amount {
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

    fn video(&self, scope: Scope) -> [Question; 4] {
        let video = scope.video(self.config);
        [
            self.codec(&video),
            self.quality(&video, scope),
            self.rate(&video),
            self.resolution(&video),
        ]
        .map(|question| self.named_after(question, scope))
    }

    fn named_after(&self, question: Question, scope: Scope) -> Question {
        let named = |setting: String| match scope {
            Scope::Replay => setting,
            Scope::Recording => phrase(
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

    fn codec(&self, video: &RecordVideo) -> Question {
        let encoder = self.config.video.encoder;
        let codecs = self.encoders.codecs(self.language, encoder);
        let help = self
            .encoders
            .codec_help(self.language, encoder, video.codec);
        let label = self.text("settings.replay.codec");
        let codecs = answers(codecs, Answer::Codec);
        Question::new(label, Look::SideBySide, codecs, Answer::Codec(video.codec))
            .with_help(help.unwrap_or_default())
    }

    fn quality(&self, video: &RecordVideo, scope: Scope) -> Question {
        let qualities = named(self.language, &QUALITIES, |quality| match quality {
            VideoQuality::Quality => "settings.replay.qualities.quality",
            VideoQuality::Balanced => "settings.replay.qualities.balanced",
            VideoQuality::Light => "settings.replay.qualities.light",
            VideoQuality::Custom => "settings.replay.qualities.custom",
        });
        let estimate = match scope {
            Scope::Replay => self.replay,
            Scope::Recording => self.recording,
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
        let choices = answers(self.encoders.choices(self.language), Answer::Encoder);
        let help = self.encoders.help(self.language, current);
        let label = self.text("settings.replay.encoder");
        Question::new(label, Look::SideBySide, choices, Answer::Encoder(current))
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
mod tests {
    use palaclips_engine::config::AUDIO_KBPS;
    use palaclips_engine::encode::Size;
    use palaclips_engine::engine::estimate_replay_of;

    use super::*;
    use crate::i18n::Language;

    fn asked(config: &EngineConfig, source: Option<Size>, tab: QualityTab) -> Vec<Question> {
        let replay = source.map(|source| estimate_replay_of(config, source));
        let recording = source.map(|source| estimate_replay_of(&config.for_recording(), source));
        let facts = Facts {
            language: Language::Fr,
            config,
            replay: replay.as_ref(),
            recording: recording.as_ref(),
            encoders: &Encoders::default(),
            free_memory: None,
        };
        facts.questions(tab)
    }

    fn screen(height: u32) -> Option<Size> {
        Some(Size::new(height * 16 / 9, height))
    }

    fn question(config: &EngineConfig, tab: QualityTab, label: &str) -> Question {
        let mut questions = asked(config, screen(1440), tab).into_iter();
        let found = questions.find(|question| question.label == label);
        found.unwrap_or_else(|| panic!("no question named {label}"))
    }

    fn texts(question: &Question) -> Vec<&str> {
        let offers = question.offers.iter();
        offers.map(|offer| offer.text.as_str()).collect()
    }

    fn chosen(question: &Question) -> &str {
        let mut offers = question.offers.iter();
        let chosen = offers.find(|offer| offer.value == question.chosen);
        chosen.map_or("", |offer| &offer.text)
    }

    fn after(config: &EngineConfig, answer: Answer, scope: Scope) -> EngineConfig {
        let mut config = config.clone();
        answer.apply(&mut config, &mut Encoders::default(), scope, 1440);
        config
    }

    fn with_a_recording_of_its_own() -> EngineConfig {
        let mut config = EngineConfig::default();
        super::super::follow_the_replay(&mut config, false);
        config
    }

    #[test]
    fn each_tab_asks_its_own_questions() {
        let labels = |config: &EngineConfig, tab| {
            let questions = asked(config, screen(1440), tab).into_iter();
            questions.map(|question| question.label).collect::<Vec<_>>()
        };
        let follows = EngineConfig::default();
        let video = [
            "Codec",
            "Qualité",
            "Images par seconde",
            "Résolution de sortie",
        ];
        let replay = labels(&follows, QualityTab::Replay);
        assert_eq!(replay[..3], ["Durée du replay", "Après l'appui", "Tampon"]);
        assert_eq!(replay[3..], video);
        assert!(labels(&follows, QualityTab::Recording).is_empty());
        let own = with_a_recording_of_its_own();
        assert_eq!(labels(&own, QualityTab::Recording), video);
        let common = [
            "Encodeur",
            "Intervalle d'images clés",
            "Quand le GPU est à fond",
            "Codec audio",
            "Débit audio",
        ];
        assert_eq!(labels(&own, QualityTab::Common), common);
    }

    #[test]
    fn every_answer_that_is_offered_is_accepted_and_becomes_the_chosen_one() {
        let config = with_a_recording_of_its_own();
        for source in [200, 360, 720, 1080, 1440, 2160].map(screen) {
            for tab in QualityTab::ALL {
                for (place, question) in asked(&config, source, tab).iter().enumerate() {
                    for offer in &question.offers {
                        let answered = after(&config, offer.value, Scope::of(tab));
                        assert!(answered.validate().is_ok(), "{offer:?}");
                        let again = &asked(&answered, source, tab)[place];
                        assert_eq!(chosen(again), offer.text, "{source:?}");
                    }
                }
            }
        }
        assert!(SOUND_RATES.iter().all(|kbps| AUDIO_KBPS.contains(kbps)));
    }

    #[test]
    fn a_number_that_is_typed_is_accepted_from_one_end_to_the_other() {
        let mut config = with_a_recording_of_its_own();
        for scope in [Scope::Replay, Scope::Recording] {
            for answer in [
                Answer::Quality(VideoQuality::Custom),
                Answer::Rate(75),
                Answer::height(900),
            ] {
                config = after(&config, answer, scope);
            }
        }
        for source in [None, screen(200), screen(1080), screen(5000)] {
            for tab in [QualityTab::Replay, QualityTab::Recording] {
                let questions = asked(&config, source, tab);
                let amounts: Vec<&Amount> = questions
                    .iter()
                    .filter_map(|question| question.amount.as_ref())
                    .collect();
                assert_eq!(amounts.len(), if tab == QualityTab::Replay { 4 } else { 3 });
                for amount in amounts {
                    for value in [*amount.range.start(), *amount.range.end()] {
                        let typed = after(&config, (amount.answer)(value), Scope::of(tab));
                        assert!(typed.validate().is_ok(), "{} {value}", amount.label);
                    }
                }
            }
        }
    }

    #[test]
    fn a_value_outside_the_list_takes_its_place_in_it() {
        let mut config = EngineConfig::default();
        config.replay.duration_secs = 75;
        config.replay.after_secs = 45;
        config.video.keyframe_interval_secs = 0.25;
        config.audio.bitrate_kbps = 100;
        let length = question(&config, QualityTab::Replay, "Durée du replay");
        assert_eq!(chosen(&length), "1 min 15 s");
        assert_eq!(texts(&length)[5..8], ["1 min", "1 min 15 s", "1 min 30 s"]);
        let after = question(&config, QualityTab::Replay, "Après l'appui");
        let expected = ["Aucun", "10 s", "30 s", "45 s", "1 min", "5 min", "10 min"];
        assert_eq!(texts(&after), expected);
        let interval = question(&config, QualityTab::Common, "Intervalle d'images clés");
        assert_eq!(texts(&interval), ["0,25 s", "0,5 s", "1 s", "2 s", "4 s"]);
        let sound = question(&config, QualityTab::Common, "Débit audio");
        assert_eq!(texts(&sound)[..3], ["64 kb/s", "96 kb/s", "100 kb/s"]);
    }

    #[test]
    fn choosing_the_free_value_again_keeps_the_number_that_was_typed() {
        let config = EngineConfig::default();
        let free = |config: &EngineConfig, label| {
            let question = question(config, QualityTab::Replay, label);
            let offer = question.offers.last().expect("free").clone();
            assert_eq!(offer.text, "Libre");
            (offer.value, question.amount.map(|amount| amount.value))
        };
        for (label, first, typed) in [
            ("Images par seconde", Answer::Rate(50), Answer::Rate(75)),
            (
                "Résolution de sortie",
                Answer::height(900),
                Answer::height(800),
            ),
        ] {
            assert_eq!(free(&config, label), (first, None));
            let config = after(&config, typed, Scope::Replay);
            let (again, amount) = free(&config, label);
            assert_eq!(again, typed);
            assert!(amount.is_some());
        }
    }

    #[test]
    fn only_the_heights_below_the_source_and_the_chosen_one_are_offered() {
        let offered = |config: &EngineConfig| {
            let questions = asked(config, screen(1080), QualityTab::Replay);
            let resolution = questions.last().expect("resolution");
            texts(resolution).join(", ")
        };
        let native = EngineConfig::default();
        assert_eq!(offered(&native), "Native, 720p, Libre");
        let taller = after(&native, Answer::height(1440), Scope::Replay);
        assert_eq!(offered(&taller), "Native, 720p, 1440p, Libre");
    }

    #[test]
    fn a_question_about_the_recordings_says_it_to_a_screen_reader() {
        let config = after(
            &with_a_recording_of_its_own(),
            Answer::Rate(75),
            Scope::Recording,
        );
        let rate = question(&config, QualityTab::Recording, "Images par seconde");
        assert_eq!(rate.name, "Images par seconde (enregistrement)");
        let amount = rate.amount.expect("amount");
        let expected = "Images par seconde, valeur libre (enregistrement)";
        assert_eq!((amount.label.as_str(), amount.value), (expected, 75));
        let rate = question(&config, QualityTab::Replay, "Images par seconde");
        assert_eq!(rate.name, rate.label);
        assert!(rate.amount.is_none());
    }

    #[test]
    fn each_quality_says_the_bitrate_it_gives_at_the_chosen_size() {
        let config = after(
            &with_a_recording_of_its_own(),
            Answer::Rate(30),
            Scope::Recording,
        );
        let help = |tab| question(&config, tab, "Qualité").help.text;
        let expected = "Règle le débit de la vidéo. En 2560×1440 à 60 i/s : \
            Qualité 66,4 Mb/s, Équilibré 39,8 Mb/s, Léger 17,7 Mb/s.";
        let spoken = |help: String| help.replace('\u{a0}', " ").replace('\u{2060}', "");
        let replay = help(QualityTab::Replay);
        assert!(replay.contains("66,4\u{a0}Mb/\u{2060}s"), "{replay}");
        assert_eq!(spoken(replay), expected);
        let recording = spoken(help(QualityTab::Recording));
        assert!(recording.contains("30 i/s : Qualité 33,2 Mb/s"));
        let unknown = asked(&config, None, QualityTab::Replay);
        assert_eq!(unknown[4].help, Help::default());
    }

    #[test]
    fn a_free_bitrate_is_shown_to_the_nearest_megabit() {
        let mut config = EngineConfig::default();
        config.video.quality = VideoQuality::Custom;
        for (kbps, shown) in [(12_000, 12), (12_499, 12), (12_500, 13)] {
            config.video.bitrate_kbps = kbps;
            let quality = question(&config, QualityTab::Replay, "Qualité");
            assert_eq!(quality.amount.map(|amount| amount.value), Some(shown));
        }
    }
}

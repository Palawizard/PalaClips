use palaclips_engine::EngineConfig;
use palaclips_engine::config::{EncoderChoice, OutputResolution, RecordVideo, VideoCodec};
use palaclips_engine::encode::{AdapterInfo, EncoderInfo, pick_encoder};
use palaclips_engine::events::Localized;

use super::MOST_HEIGHT;
use super::questions::Help;
use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::choices::Offer;
use crate::view::destination::Section;
use crate::view::format::enumerated;
use crate::view::last_list::LastList;
use crate::view::quality_tabs::QualityTab;
use crate::view::settings::defaults;

const CPU_FPS: u32 = 30;
const CPU_HEIGHT: u32 = 1080;
const CODECS: [VideoCodec; 3] = [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1];
const CHOICES: [EncoderChoice; 3] = [
    EncoderChoice::Auto,
    EncoderChoice::Hardware,
    EncoderChoice::Cpu,
];

const USUAL: EncoderChoice = EncoderChoice::Auto;

fn choice_key(choice: EncoderChoice) -> &'static str {
    match choice {
        EncoderChoice::Auto => "settings.replay.encoders.auto",
        EncoderChoice::Hardware | EncoderChoice::Device(_) => "settings.replay.encoders.hardware",
        EncoderChoice::Cpu => "settings.replay.encoders.cpu",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chip {
    Graphics,
    Processor,
}

#[derive(Debug, Clone, Copy)]
struct Heavy {
    fps: u32,
    resolution: OutputResolution,
    codec: VideoCodec,
}

impl Heavy {
    fn of(video: RecordVideo) -> Self {
        Self {
            fps: video.fps,
            resolution: video.resolution,
            codec: video.codec,
        }
    }

    fn back_in(self, video: RecordVideo) -> RecordVideo {
        RecordVideo {
            fps: self.fps,
            resolution: self.resolution,
            codec: self.codec,
            ..video
        }
    }
}

// What makes the video when the choice is left to PalaClips, with the codecs it can write.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    Unread,
    Unreadable(Localized),
    Nothing,
    Processor(String),
    Graphics(String),
}

// Until the encoders are read, none is said to be missing.
#[derive(Debug, Default)]
pub struct Encoders {
    list: LastList<EncoderInfo>,
    output: Option<AdapterInfo>,
    // What the processor could not keep up with, for the return to the graphics card.
    before_the_processor: Option<(Heavy, Option<Heavy>)>,
}

impl Encoders {
    pub fn set_output(&mut self, output: Option<AdapterInfo>) {
        self.output = output;
    }

    pub fn output(&self) -> Option<&AdapterInfo> {
        self.output.as_ref()
    }

    // Auto offers the codecs reachable on either candidate. The hardware
    // table, on the other hand, describes just one resolved device.
    fn candidate(&self, encoder: &EncoderInfo, choice: EncoderChoice) -> bool {
        encoder.on_device(choice)
            || (choice == EncoderChoice::Auto
                && self
                    .output()
                    .is_some_and(|card| encoder.on_device(EncoderChoice::Device(card.id))))
    }

    pub fn selected(&self, config: &EngineConfig) -> EncoderChoice {
        let choice = config.video.encoder;
        if choice != EncoderChoice::Auto || !self.list.is_known() {
            return choice;
        }
        if let Some(card) = self.output() {
            let preferred = EncoderChoice::Device(card.id);
            let supports = |codec| self.available(preferred).any(|e| e.codec == codec);
            if supports(config.video.codec) && config.record.video.is_none_or(|v| supports(v.codec))
            {
                return preferred;
            }
        }
        if self.available(EncoderChoice::Hardware).next().is_some() {
            EncoderChoice::Hardware
        } else {
            EncoderChoice::Cpu
        }
    }

    pub fn capture_card(&self, choice: EncoderChoice) -> Option<&AdapterInfo> {
        let mut cards = self.list.items().iter().filter_map(|e| e.adapter.as_ref());
        match choice {
            EncoderChoice::Device(id) => cards.find(|card| card.id == id),
            _ => cards
                .find(|card| card.is_default)
                .or_else(|| self.output().filter(|card| card.is_default)),
        }
    }

    pub fn answered(&mut self, answer: Result<Vec<EncoderInfo>, Localized>) {
        self.list.answered(answer);
    }

    pub fn forget_what_was_lowered(&mut self) {
        self.before_the_processor = None;
    }

    pub fn reading(&self, language: Language) -> Reading {
        if !self.list.is_known() {
            let error = self.list.error().cloned();
            return error.map_or(Reading::Unread, Reading::Unreadable);
        }
        let codecs = |chip| {
            let working: Vec<VideoCodec> = self.working(chip).collect();
            let shown = CODECS.into_iter().filter(|codec| working.contains(codec));
            let names = shown.map(|codec| codec_name(language, codec));
            names.collect::<Vec<_>>().join(" · ")
        };
        if self.works(Chip::Graphics) {
            Reading::Graphics(codecs(Chip::Graphics))
        } else if self.works(Chip::Processor) {
            Reading::Processor(codecs(Chip::Processor))
        } else {
            Reading::Nothing
        }
    }

    fn works(&self, chip: Chip) -> bool {
        self.working(chip).next().is_some()
    }

    fn working(&self, chip: Chip) -> impl Iterator<Item = VideoCodec> {
        let hardware = chip == Chip::Graphics;
        let listed = self.list.items().iter();
        listed
            .filter(move |encoder| {
                encoder.hardware == hardware
                    && encoder.is_available()
                    && self.candidate(encoder, EncoderChoice::Auto)
            })
            .map(|encoder| encoder.codec)
    }

    fn chip(&self, choice: EncoderChoice) -> Option<Chip> {
        match choice {
            EncoderChoice::Hardware | EncoderChoice::Device(_) => Some(Chip::Graphics),
            EncoderChoice::Cpu => Some(Chip::Processor),
            EncoderChoice::Auto if !self.list.is_known() => None,
            EncoderChoice::Auto if self.works(Chip::Graphics) => Some(Chip::Graphics),
            EncoderChoice::Auto => Some(Chip::Processor),
        }
    }

    pub fn choices(&self, language: Language, current: EncoderChoice) -> Vec<Offer<EncoderChoice>> {
        let missing = |choice| match choice {
            EncoderChoice::Auto => false,
            EncoderChoice::Hardware | EncoderChoice::Device(_) => {
                self.available(choice).next().is_none()
            }
            EncoderChoice::Cpu => !self.works(Chip::Processor),
        };
        let mut choices: Vec<_> = CHOICES
            .into_iter()
            .map(|choice| Offer {
                disabled: self.list.is_known() && missing(choice),
                ..Offer::new(choice, text(language, choice_key(choice)))
            })
            .collect();
        let mut cards = Vec::new();
        for encoder in self
            .list
            .items()
            .iter()
            .filter(|e| e.hardware && e.is_available())
        {
            let Some(card) = &encoder.adapter else {
                continue;
            };
            let choice = EncoderChoice::Device(card.id);
            if cards.iter().any(|offer: &Offer<_>| offer.value == choice) {
                continue;
            }
            let backend = match encoder.name.rsplit('_').next() {
                Some("nvenc") => "NVENC",
                Some("amf") => "AMF",
                Some("qsv") => "Quick Sync",
                _ => &encoder.description,
            };
            let label = format!("{backend} · {}", card.name);
            cards.push(Offer::new(choice, label));
        }
        // A choice made before the cards had their own names stays shown until it is replaced.
        if !cards.is_empty() && current != EncoderChoice::Hardware {
            choices.remove(1);
        }
        if matches!(current, EncoderChoice::Device(_)) && missing(current) {
            let key = self.unread_key().unwrap_or("settings.hardware.missing");
            cards.push(Offer {
                disabled: true,
                ..Offer::new(current, text(language, key))
            });
        }
        for i in 0..cards.len() {
            if cards
                .iter()
                .enumerate()
                .any(|(j, other)| j != i && cards[i].text == other.text)
            {
                let name = cards[i].text.clone();
                for (n, card) in cards
                    .iter_mut()
                    .filter(|card| card.text == name)
                    .enumerate()
                {
                    card.text = format!("{name} #{}", n + 1);
                }
            }
        }
        choices.splice(1..1, cards);
        choices
    }

    pub fn available(&self, choice: EncoderChoice) -> impl Iterator<Item = &EncoderInfo> {
        let chip = self.chip(choice);
        self.list.items().iter().filter(move |encoder| {
            encoder.is_available()
                && self.candidate(encoder, choice)
                && encoder.hardware == (chip == Some(Chip::Graphics))
        })
    }

    pub fn capabilities(&self, choice: EncoderChoice) -> Vec<&EncoderInfo> {
        CODECS
            .into_iter()
            .flat_map(|codec| self.available(choice).filter(move |e| e.codec == codec))
            .collect()
    }

    fn unread_key(&self) -> Option<&'static str> {
        let refused = self.list.error().is_some();
        (!self.list.is_known()).then_some(if refused {
            "settings.hardware.unknown"
        } else {
            "settings.hardware.checking"
        })
    }

    pub fn processor_name(&self, language: Language, choice: EncoderChoice) -> String {
        if let Some(key) = self.unread_key() {
            return text(language, key);
        }
        if self.chip(choice) == Some(Chip::Processor) {
            return "CPU".into();
        }
        self.available(choice)
            .find_map(|e| e.adapter.as_ref())
            .map_or_else(
                || text(language, "settings.hardware.missing"),
                |card| card.name.clone(),
            )
    }

    pub fn codecs(&self, language: Language, choice: EncoderChoice) -> Vec<Offer<VideoCodec>> {
        let missing = self.missing_codecs(choice);
        let codecs = CODECS.into_iter().map(|codec| Offer {
            disabled: missing.contains(&codec),
            ..Offer::new(codec, codec_name(language, codec))
        });
        codecs.collect()
    }

    fn missing_codecs(&self, choice: EncoderChoice) -> Vec<VideoCodec> {
        if !self.list.is_known() {
            return Vec::new();
        }
        let working: Vec<VideoCodec> = self.available(choice).map(|e| e.codec).collect();
        let missing = CODECS.into_iter();
        missing.filter(|codec| !working.contains(codec)).collect()
    }

    fn processor_codec(&self, wanted: VideoCodec) -> VideoCodec {
        let used = pick_encoder(self.list.items(), wanted, EncoderChoice::Cpu);
        used.map_or(wanted, |encoder| encoder.codec)
    }

    // The codec of the files, when the processor makes them.
    pub fn processor_codec_of(&self, config: &EngineConfig) -> Option<VideoCodec> {
        let chip = self.chip(config.video.encoder)?;
        (chip == Chip::Processor).then(|| self.processor_codec(config.video.codec))
    }

    pub fn codec_help(
        &self,
        language: Language,
        choice: EncoderChoice,
        codec: VideoCodec,
    ) -> Option<String> {
        let missing = self.missing_codecs(choice);
        if missing.is_empty() {
            return None;
        }
        let on_the_processor = self.chip(choice) == Some(Chip::Processor);
        let used = self.processor_codec(codec);
        if on_the_processor && used != codec {
            let params = [
                ("codec", codec_name(language, codec).into()),
                ("fallback", codec_name(language, used).into()),
            ];
            return Some(phrase(
                language,
                "settings.replay.codecFallbackCpu",
                &params,
            ));
        }
        let key = if on_the_processor {
            "settings.replay.codecUnavailableCpu"
        } else {
            "settings.replay.codecUnavailable"
        };
        let names = missing.into_iter().map(|codec| codec_name(language, codec));
        let names = enumerated(language, &names.collect::<Vec<_>>());
        Some(phrase(language, key, &[("codecs", names.into())]))
    }

    pub fn help(&self, language: Language, choice: EncoderChoice) -> Option<Help> {
        if !self.list.is_known() {
            let error = self.list.error()?;
            return Some(Help {
                text: message(language, error),
                warns: true,
            });
        }
        let (key, warns) = match (self.chip(choice)?, choice) {
            (Chip::Graphics, EncoderChoice::Device(_))
                if self.available(choice).next().is_none() =>
            {
                ("messages.adapter_unavailable", true)
            }
            (Chip::Graphics, EncoderChoice::Auto) => ("settings.replay.encoderGpu", false),
            (Chip::Graphics, _) => return None,
            (Chip::Processor, _) if self.works(Chip::Graphics) => {
                ("settings.replay.encoderCpu", true)
            }
            (Chip::Processor, _) => ("settings.replay.encoderCpuNoGpu", true),
        };
        Some(Help {
            text: text(language, key),
            warns,
        })
    }

    pub fn choose(&mut self, config: &mut EngineConfig, choice: EncoderChoice, source: u32) {
        let chosen = self.chosen(config, choice, source);
        self.remember_the_quality(config, choice);
        *config = chosen;
    }

    fn remember_the_quality(&mut self, config: &EngineConfig, choice: EncoderChoice) {
        match (self.chip(config.video.encoder), self.chip(choice)) {
            (Some(Chip::Processor), Some(Chip::Processor)) | (_, None) => {}
            (_, Some(Chip::Processor)) => {
                self.before_the_processor = Some((
                    Heavy::of(QualityTab::Replay.video(config)),
                    config.record.video.map(Heavy::of),
                ));
            }
            (_, Some(Chip::Graphics)) => self.before_the_processor = None,
        }
    }

    fn chosen(&self, config: &EngineConfig, choice: EncoderChoice, source: u32) -> EngineConfig {
        let before = self.chip(config.video.encoder);
        let mut config = config.clone();
        config.video.encoder = choice;
        match self.chip(choice) {
            // What was raised again on the processor is a choice of its own.
            Some(Chip::Processor) if before != Some(Chip::Processor) => {
                self.lower_for_the_processor(&mut config, source);
            }
            Some(Chip::Graphics) => {
                let kept = self.before_the_processor;
                if let Some((replay, recording)) = kept.filter(|_| before == Some(Chip::Processor))
                {
                    for (scope, kept) in tabs(&config).into_iter().zip([Some(replay), recording]) {
                        if let Some(kept) = kept {
                            let video = kept.back_in(scope.video(&config));
                            scope.change_video(&mut config, video);
                        }
                    }
                }
                let codecs = self.capabilities(choice);
                if let Some(first) = codecs.first() {
                    for scope in tabs(&config) {
                        let mut video = scope.video(&config);
                        if !codecs.iter().any(|e| e.codec == video.codec) {
                            video.codec = first.codec;
                            scope.change_video(&mut config, video);
                        }
                    }
                }
            }
            Some(Chip::Processor) | None => {}
        }
        config
    }

    fn uses_processor(&self, config: &EngineConfig) -> bool {
        self.chip(config.video.encoder) == Some(Chip::Processor)
            && (!self.list.is_known() || self.works(Chip::Processor))
    }

    // A game cannot spare what a full quality takes from the processor.
    pub fn lower_for_the_processor(&self, config: &mut EngineConfig, source: u32) {
        if !self.uses_processor(config) {
            return;
        }
        for tab in tabs(config) {
            let mut video = Self::processor_quality(tab.video(config), source);
            video.codec = self.processor_codec(video.codec);
            tab.change_video(config, video);
        }
    }

    // While the source is not measured, whether its height is too much is not known: the choice stays.
    pub fn lower_the_defaults(
        &self,
        defaults: &mut EngineConfig,
        saved: &EngineConfig,
        source: Option<u32>,
    ) {
        if !self.uses_processor(defaults) {
            return;
        }
        // The codecs belong to another section, which has its own way back.
        for tab in tabs(defaults) {
            let mut video =
                Self::processor_quality(tab.video(defaults), source.unwrap_or(MOST_HEIGHT));
            if source.is_none() {
                video.resolution = tab.video(saved).resolution;
            }
            tab.change_video(defaults, video);
        }
    }

    // Leaving a card or going back to it changes the quality, whoever makes the choice.
    pub fn restored(&self, saved: &EngineConfig, source: u32) -> EngineConfig {
        let config = self.chosen(saved, USUAL, source);
        let mut restored = defaults::restored(Section::Hardware, &config);
        for tab in tabs(&restored) {
            // The usual codec may be one the processor does not have.
            if self.uses_processor(&restored) {
                let mut video = tab.video(&restored);
                video.codec = self.processor_codec(video.codec);
                tab.change_video(&mut restored, video);
            }
        }
        restored
    }

    pub fn restore(&mut self, saved: &EngineConfig, source: u32) -> EngineConfig {
        let restored = self.restored(saved, source);
        self.remember_the_quality(saved, USUAL);
        restored
    }

    fn processor_quality(video: RecordVideo, source: u32) -> RecordVideo {
        let height = match video.resolution {
            OutputResolution::Native => source,
            OutputResolution::Height { height } => height,
        };
        RecordVideo {
            fps: video.fps.min(CPU_FPS),
            resolution: if height > CPU_HEIGHT {
                OutputResolution::Height { height: CPU_HEIGHT }
            } else {
                video.resolution
            },
            ..video
        }
    }
}

fn tabs(config: &EngineConfig) -> Vec<QualityTab> {
    let recording = config.record.video.map(|_| QualityTab::Recording);
    [QualityTab::Replay].into_iter().chain(recording).collect()
}

fn codec_name(language: Language, codec: VideoCodec) -> String {
    let key = match codec {
        VideoCodec::H264 => "codecs.h264",
        VideoCodec::Hevc => "codecs.hevc",
        VideoCodec::Av1 => "codecs.av1",
    };
    text(language, key)
}

#[cfg(test)]
mod tests;

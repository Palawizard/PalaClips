use palaclips_engine::EngineConfig;
use palaclips_engine::config::{EncoderChoice, OutputResolution, RecordVideo, VideoCodec};
use palaclips_engine::encode::{EncoderInfo, pick_encoder};
use palaclips_engine::events::Localized;

use super::MOST_HEIGHT;
use super::questions::Help;
use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::choices::Offer;
use crate::view::format::enumerated;
use crate::view::last_list::LastList;
use crate::view::quality_tabs::QualityTab;

const CPU_FPS: u32 = 30;
const CPU_HEIGHT: u32 = 1080;
const CODECS: [VideoCodec; 3] = [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1];
const CHOICES: [EncoderChoice; 3] = [
    EncoderChoice::Auto,
    EncoderChoice::Hardware,
    EncoderChoice::Cpu,
];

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
    // What the processor could not keep up with, for the return to the graphics card.
    before_the_processor: Option<(Heavy, Option<Heavy>)>,
}

impl Encoders {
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
                    && encoder.on_device(EncoderChoice::Auto)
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
            EncoderChoice::Hardware => !self.works(Chip::Graphics),
            EncoderChoice::Cpu => !self.works(Chip::Processor),
            EncoderChoice::Device(_) => self.available(choice).next().is_none(),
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
        // Keep a legacy hardware-only preference visible until the user replaces it.
        if !cards.is_empty() && current != EncoderChoice::Hardware {
            choices.remove(1);
        }
        if matches!(current, EncoderChoice::Device(_)) && missing(current) {
            let key = if self.list.is_known() {
                "settings.hardware.missing"
            } else {
                "settings.hardware.checking"
            };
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
                && encoder.on_device(choice)
                && encoder.hardware == (chip == Some(Chip::Graphics))
        })
    }

    pub fn capabilities(&self, choice: EncoderChoice) -> Vec<&EncoderInfo> {
        CODECS
            .into_iter()
            .flat_map(|codec| self.available(choice).filter(move |e| e.codec == codec))
            .collect()
    }

    pub fn processor_name(&self, language: Language, choice: EncoderChoice) -> String {
        if !self.list.is_known() {
            return text(language, "settings.hardware.checking");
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
        let before = self.chip(config.video.encoder);
        config.video.encoder = choice;
        match self.chip(choice) {
            Some(Chip::Processor) => {
                if before != Some(Chip::Processor) {
                    self.before_the_processor = Some((
                        Heavy::of(QualityTab::Replay.video(config)),
                        config.record.video.map(Heavy::of),
                    ));
                }
                self.lower_for_the_processor(config, source);
            }
            Some(Chip::Graphics) => {
                let kept = self.before_the_processor.take();
                if let Some((replay, recording)) = kept.filter(|_| before == Some(Chip::Processor))
                {
                    for (scope, kept) in tabs(config).into_iter().zip([Some(replay), recording]) {
                        if let Some(kept) = kept {
                            scope.change_video(config, kept.back_in(scope.video(config)));
                        }
                    }
                }
                let codecs = self.capabilities(choice);
                if let Some(first) = codecs.first() {
                    for scope in tabs(config) {
                        let mut video = scope.video(config);
                        if !codecs.iter().any(|e| e.codec == video.codec) {
                            video.codec = first.codec;
                            scope.change_video(config, video);
                        }
                    }
                }
            }
            None => {}
        }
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
        // Restoring Replay & quality must not change the codecs owned by Hardware.
        for tab in tabs(defaults) {
            let mut video =
                Self::processor_quality(tab.video(defaults), source.unwrap_or(MOST_HEIGHT));
            if source.is_none() {
                video.resolution = tab.video(saved).resolution;
            }
            tab.change_video(defaults, video);
        }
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
mod tests {
    use super::*;

    const SOURCE: u32 = 1440;

    fn encoder(codec: VideoCodec, hardware: bool, works: bool) -> EncoderInfo {
        EncoderInfo {
            adapter: None,
            name: format!("{codec:?}-{hardware}"),
            description: String::new(),
            codec,
            hardware,
            failure: (!works).then(|| "refused".into()),
        }
    }

    fn known(graphics: &[VideoCodec]) -> Encoders {
        let mut list = vec![
            encoder(VideoCodec::H264, false, true),
            encoder(VideoCodec::Av1, false, true),
        ];
        list.extend(CODECS.map(|codec| encoder(codec, true, graphics.contains(&codec))));
        let mut encoders = Encoders::default();
        encoders.answered(Ok(list));
        encoders
    }

    fn config(fps: u32, resolution: OutputResolution, codec: VideoCodec) -> EngineConfig {
        let mut config = EngineConfig::default();
        config.video.fps = fps;
        config.video.resolution = resolution;
        config.video.codec = codec;
        config
    }

    fn disabled<T: Copy>(offers: &[Offer<T>]) -> Vec<bool> {
        offers.iter().map(|offer| offer.disabled).collect()
    }

    fn help(encoders: &Encoders, choice: EncoderChoice) -> Option<(String, bool)> {
        let help = encoders.help(Language::Fr, choice);
        help.map(|help| (help.text, help.warns))
    }

    fn said(key: &str, warns: bool) -> Option<(String, bool)> {
        Some((text(Language::Fr, key), warns))
    }

    #[test]
    fn nothing_is_missing_nor_lowered_while_the_encoders_are_unknown() {
        let mut encoders = Encoders::default();
        let fast = config(144, OutputResolution::Native, VideoCodec::Hevc);
        for refused in [false, true] {
            if refused {
                encoders.answered(Err(Localized::new("internal_error")));
            }
            assert_eq!(
                disabled(&encoders.choices(Language::Fr, EncoderChoice::Auto)),
                [false; 3]
            );
            let codecs = encoders.codecs(Language::Fr, EncoderChoice::Auto);
            assert_eq!(disabled(&codecs), [false; 3]);
            let mut chosen = fast.clone();
            chosen.video.encoder = EncoderChoice::Hardware;
            encoders.choose(&mut chosen, EncoderChoice::Auto, SOURCE);
            assert_eq!(chosen, fast);
            assert_eq!(encoders.processor_codec_of(&chosen), None);
            let expected = refused.then(|| {
                let error = Localized::new("internal_error");
                (message(Language::Fr, &error), true)
            });
            assert_eq!(help(&encoders, EncoderChoice::Auto), expected);
        }
    }

    #[test]
    fn the_processor_gets_a_video_it_can_follow_and_the_card_gets_its_own_back() {
        let mut encoders = known(&CODECS);
        let mut config = config(144, OutputResolution::Native, VideoCodec::Hevc);
        let own = RecordVideo {
            resolution: OutputResolution::Height { height: 720 },
            codec: VideoCodec::Av1,
            fps: 60,
            ..RecordVideo::from_video(&config.video)
        };
        config.record.video = Some(own);
        let before = config.clone();
        encoders.choose(&mut config, EncoderChoice::Cpu, SOURCE);
        let video = QualityTab::Replay.video(&config);
        assert_eq!((video.fps, video.codec), (30, VideoCodec::H264));
        assert_eq!(video.resolution, OutputResolution::Height { height: 1080 });
        let lowered = RecordVideo { fps: 30, ..own };
        assert_eq!(config.record.video, Some(lowered));
        config.video.quality = palaclips_engine::config::VideoQuality::Light;
        encoders.choose(&mut config, EncoderChoice::Auto, SOURCE);
        assert_eq!(config.record.video, before.record.video);
        assert_eq!(config.video.fps, 144);
        assert_eq!(config.video.resolution, OutputResolution::Native);
        assert_eq!(config.video.codec, VideoCodec::Hevc);
        assert_ne!(config.video.quality, before.video.quality);
    }

    #[test]
    fn only_the_processor_has_its_video_lowered() {
        let heavy = || config(60, OutputResolution::Native, VideoCodec::H264);
        let lowered = |encoders: &Encoders, mut config: EngineConfig| {
            encoders.lower_for_the_processor(&mut config, SOURCE);
            config
        };
        assert_eq!(lowered(&Encoders::default(), heavy()), heavy());
        assert_eq!(lowered(&known(&[VideoCodec::H264]), heavy()), heavy());
        let light = lowered(&known(&[]), heavy());
        assert_eq!(light.video.fps, 30);
        let height = OutputResolution::Height { height: 1080 };
        assert_eq!(light.video.resolution, height);
        assert_eq!(lowered(&known(&[]), light.clone()), light);
        let mut none_works = Encoders::default();
        none_works.answered(Ok(vec![encoder(VideoCodec::H264, false, false)]));
        assert_eq!(lowered(&none_works, heavy()), heavy());
    }

    #[test]
    fn restoring_quality_on_a_software_only_pc_preserves_the_hardware_page_codec() {
        let saved = config(60, OutputResolution::Native, VideoCodec::Hevc);
        for source in [None, Some(SOURCE)] {
            let mut defaults = crate::view::settings::defaults::restored(
                crate::view::destination::Section::Replay,
                &saved,
            );
            known(&[]).lower_the_defaults(&mut defaults, &saved, source);
            assert_eq!(defaults.video.fps, CPU_FPS);
            assert_eq!(defaults.video.codec, VideoCodec::Hevc);
            assert_eq!(defaults.video.encoder, saved.video.encoder);
        }
    }

    #[test]
    fn defaults_keep_the_size_that_was_chosen_while_the_source_is_not_measured() {
        let native = config(30, OutputResolution::Native, VideoCodec::H264);
        let small = OutputResolution::Height { height: 1080 };
        let restored = |source| {
            let mut defaults = config(60, OutputResolution::Native, VideoCodec::H264);
            known(&[]).lower_the_defaults(&mut defaults, &native, source);
            (defaults.video.fps, defaults.video.resolution)
        };
        assert_eq!(restored(None), (30, OutputResolution::Native));
        assert_eq!(restored(Some(1080)), (30, OutputResolution::Native));
        assert_eq!(restored(Some(SOURCE)), (30, small));
        let graphics = known(&[VideoCodec::H264]);
        let mut defaults = config(60, OutputResolution::Native, VideoCodec::H264);
        let chosen = config(30, small, VideoCodec::H264);
        graphics.lower_the_defaults(&mut defaults, &chosen, None);
        assert_eq!(defaults.video.resolution, OutputResolution::Native);
    }

    #[test]
    fn a_recording_that_follows_the_replay_still_follows_it_on_the_processor() {
        let mut encoders = known(&CODECS);
        let mut config = config(60, OutputResolution::Native, VideoCodec::H264);
        encoders.choose(&mut config, EncoderChoice::Cpu, 1080);
        assert_eq!(config.record.video, None);
        assert_eq!(config.video.resolution, OutputResolution::Native);
    }

    #[test]
    fn what_was_lowered_is_forgotten_with_the_page() {
        let mut encoders = known(&CODECS);
        let mut config = config(144, OutputResolution::Native, VideoCodec::H264);
        encoders.choose(&mut config, EncoderChoice::Cpu, SOURCE);
        encoders.forget_what_was_lowered();
        encoders.choose(&mut config, EncoderChoice::Hardware, SOURCE);
        assert_eq!(config.video.fps, 30);
    }

    #[test]
    fn a_missing_saved_adapter_stays_visible_and_cannot_offer_another_cards_codecs() {
        use palaclips_engine::config::{AdapterId, AdapterLocation};
        let saved = EncoderChoice::Device(AdapterId {
            vendor: 0x1002,
            device: 5,
            subsystem: 0,
            location: AdapterLocation::Pci([2, 0, 0]),
        });
        let encoders = known(&CODECS);
        let choices = encoders.choices(Language::ZhCn, saved);
        assert!(choices.iter().any(|row| row.value == saved && row.disabled));
        assert!(encoders.capabilities(saved).is_empty());
        assert_eq!(disabled(&encoders.codecs(Language::ZhCn, saved)), [true; 3]);
        assert!(encoders.help(Language::ZhCn, saved).expect("missing").warns);
    }

    #[test]
    fn a_computer_without_a_working_card_says_it_and_only_offers_its_processor() {
        let encoders = known(&[]);
        let choices = encoders.choices(Language::Fr, EncoderChoice::Auto);
        assert_eq!(disabled(&choices), [false, true, false]);
        let codecs = encoders.codecs(Language::Fr, EncoderChoice::Auto);
        assert_eq!(disabled(&codecs), [false, true, false]);
        let expected = said("settings.replay.encoderCpuNoGpu", true);
        assert_eq!(help(&encoders, EncoderChoice::Auto), expected);
        let hevc = config(30, OutputResolution::Native, VideoCodec::Hevc);
        let used = encoders.processor_codec_of(&hevc);
        assert_eq!(used, Some(VideoCodec::H264));
    }

    #[test]
    fn the_help_names_the_chip_that_encodes() {
        let encoders = known(&[VideoCodec::H264]);
        let expected = said("settings.replay.encoderGpu", false);
        assert_eq!(help(&encoders, EncoderChoice::Auto), expected);
        assert_eq!(help(&encoders, EncoderChoice::Hardware), None);
        let expected = said("settings.replay.encoderCpu", true);
        assert_eq!(help(&encoders, EncoderChoice::Cpu), expected);
    }

    #[test]
    fn the_codecs_that_are_missing_are_named() {
        let codec_help =
            |encoders: &Encoders, choice, codec| encoders.codec_help(Language::En, choice, codec);
        let some = known(&[VideoCodec::H264]);
        let on_the_card = codec_help(&some, EncoderChoice::Hardware, VideoCodec::H264);
        let expected = "Not available on this graphics card: HEVC, AV1.";
        assert_eq!(on_the_card.as_deref(), Some(expected));
        let on_the_processor = codec_help(&some, EncoderChoice::Cpu, VideoCodec::Av1);
        let expected = "Not available on the processor: HEVC.";
        assert_eq!(on_the_processor.as_deref(), Some(expected));
        let replaced = codec_help(&some, EncoderChoice::Cpu, VideoCodec::Hevc);
        let expected = "HEVC isn't available on the processor: H.264 is used instead.";
        assert_eq!(replaced.as_deref(), Some(expected));
        let every = known(&CODECS);
        let nothing = codec_help(&every, EncoderChoice::Auto, VideoCodec::H264);
        assert_eq!(nothing, None);
    }
}

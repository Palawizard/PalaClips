use palaclips_engine::config::{EncoderChoice, VideoCodec};
use palaclips_engine::encode::EncoderInfo;

use super::{CODECS, Chip, Encoders, Offer, codec_name, enumerated};
use crate::i18n::{Language, phrase};

// The other video of the same settings, with its codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beside {
    Replay(VideoCodec),
    Recording(VideoCodec),
}

impl Encoders {
    pub fn codecs(
        &self,
        language: Language,
        choice: EncoderChoice,
        other: Option<Beside>,
    ) -> Vec<Offer<VideoCodec>> {
        let missing = self.missing_codecs(choice, other);
        let codecs = CODECS.into_iter().map(|codec| Offer {
            disabled: missing.contains(&codec),
            ..Offer::new(codec, codec_name(language, codec))
        });
        codecs.collect()
    }

    // One card makes both videos, and in automatic the codec of the replay decides which one.
    pub(super) fn codecs_with(
        &self,
        choice: EncoderChoice,
        other: Option<Beside>,
    ) -> Vec<VideoCodec> {
        let card = |encoder: &EncoderInfo| encoder.adapter.as_ref().map(|card| card.id);
        let makes_too = |encoder: &EncoderInfo, codec| {
            self.list.items().iter().any(|e| {
                e.is_available()
                    && e.hardware == encoder.hardware
                    && card(e) == card(encoder)
                    && e.codec == codec
            })
        };
        let together = |replay, recording| {
            let mut replays = self.available(choice).filter(|e| e.codec == replay);
            replays.any(|encoder| makes_too(encoder, recording))
        };
        let working = |other: Option<Beside>| -> Vec<VideoCodec> {
            let made = |codec: &VideoCodec| match other {
                None => together(*codec, *codec),
                Some(Beside::Replay(replay)) => together(replay, *codec),
                Some(Beside::Recording(recording)) => together(*codec, recording),
            };
            CODECS.into_iter().filter(made).collect()
        };
        let together = working(other);
        if together.is_empty() {
            working(None)
        } else {
            together
        }
    }

    fn missing_codecs(&self, choice: EncoderChoice, other: Option<Beside>) -> Vec<VideoCodec> {
        if !self.list.is_known() {
            return Vec::new();
        }
        let working = self.codecs_with(choice, other);
        let missing = CODECS.into_iter();
        missing.filter(|codec| !working.contains(codec)).collect()
    }

    pub fn codec_help(
        &self,
        language: Language,
        choice: EncoderChoice,
        codec: VideoCodec,
        other: Option<Beside>,
    ) -> Option<String> {
        let missing = self.missing_codecs(choice, other);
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
        let nowhere = self.missing_codecs(choice, None);
        let (nowhere, apart): (Vec<_>, Vec<_>) = missing
            .into_iter()
            .partition(|codec| nowhere.contains(codec));
        let told = |key, codecs: Vec<VideoCodec>| {
            let names = codecs.into_iter().map(|codec| codec_name(language, codec));
            let names = names.collect::<Vec<_>>();
            (!names.is_empty()).then(|| {
                phrase(
                    language,
                    key,
                    &[("codecs", enumerated(language, &names).into())],
                )
            })
        };
        let apart = told("settings.replay.codecOnAnotherCard", apart);
        let told: Vec<_> = told(key, nowhere).into_iter().chain(apart).collect();
        Some(told.join(" "))
    }
}

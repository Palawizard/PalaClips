use super::{AdapterInfo, EncoderInfo, pick_encoder};
use crate::config::{EncoderChoice, VideoCodec};
use crate::error::{EngineError, Result};

pub(crate) fn try_capture_route<T>(
    choice: EncoderChoice,
    output: Option<&AdapterInfo>,
    keep_the_card: bool,
    mut open: impl FnMut(EncoderChoice) -> Result<T>,
) -> Result<T> {
    let Some(card) = output.filter(|card| choice == EncoderChoice::Auto && !card.is_default) else {
        return open(choice);
    };
    let refused = match open(EncoderChoice::Device(card.id)) {
        Err(error) if another_card_may_do(&error) => error,
        result => return result,
    };
    if keep_the_card && may_pass(&refused) {
        return Err(refused);
    }
    tracing::warn!(error = %refused, card = %card.name, "the graphics card of the screen cannot be used: trying the default one");
    open(choice).map_err(|error| {
        tracing::warn!(%error, "the default graphics card cannot be used either");
        if says_more(&refused, &error) {
            refused
        } else {
            error
        }
    })
}

// The card of a codec that the default one lacks while it makes others.
pub fn stand_in(encoders: &[EncoderInfo], codec: VideoCodec) -> Option<&AdapterInfo> {
    let lacking = pick_encoder(encoders, codec, EncoderChoice::Auto);
    if !matches!(lacking, Err(EngineError::CodecUnavailable(_))) {
        return None;
    }
    let mut working = encoders.iter().filter(|e| e.hardware && e.is_available());
    working.find(|e| e.codec == codec)?.adapter.as_ref()
}

// A window goes from one screen to another: the codec chosen on the first card stays possible.
pub(crate) fn or_on_a_stand_in<T>(
    choice: EncoderChoice,
    first: Result<T>,
    card: impl FnOnce() -> Option<AdapterInfo>,
    retry: impl FnOnce(&AdapterInfo) -> Result<T>,
) -> Result<T> {
    let lacking = matches!(first, Err(EngineError::CodecUnavailable(_)));
    match (choice == EncoderChoice::Auto && lacking)
        .then(card)
        .flatten()
    {
        Some(card) => {
            tracing::info!(card = %card.name, "the codec is only made by another graphics card");
            retry(&card)
        }
        None => first,
    }
}

// A card that lacks the codec never tried the video, and one without any encoder says nothing of it.
fn says_more(refused: &EngineError, default: &EngineError) -> bool {
    matches!(
        default,
        EngineError::CodecUnavailable(_)
            | EngineError::NoHardwareEncoder
            | EngineError::NoVideoEncoder
    ) && !matches!(
        refused,
        EngineError::AdapterUnavailable | EngineError::NoHardwareEncoder
    )
}

fn another_card_may_do(error: &EngineError) -> bool {
    may_pass(error)
        || matches!(
            error,
            EngineError::NoHardwareEncoder
                | EngineError::CodecUnavailable(_)
                | EngineError::OutputUnsupported { .. }
        )
}

// What a card says while Windows wakes it up. A codec it does not have will not come.
fn may_pass(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::AdapterUnavailable | EngineError::Encoder(_) | EngineError::Capture(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AdapterId, AdapterLocation, VideoCodec};
    use crate::error::MissingTarget;

    fn display() -> AdapterInfo {
        AdapterInfo {
            id: AdapterId {
                vendor: 1,
                device: 2,
                subsystem: 3,
                location: AdapterLocation::Pci([1, 0, 0]),
            },
            name: "Output".into(),
            is_default: false,
        }
    }

    #[test]
    fn automatic_attempts_the_display_before_the_windows_default() {
        let output = display();
        let preferred = EncoderChoice::Device(output.id);
        let refusals: [(fn() -> EngineError, bool); 6] = [
            (|| EngineError::AdapterUnavailable, true),
            (|| EngineError::Encoder("refused".into()), true),
            (|| EngineError::Capture("refused".into()), true),
            (|| EngineError::NoHardwareEncoder, false),
            (|| EngineError::CodecUnavailable(VideoCodec::Av1), false),
            (too_fast, false),
        ];
        for (refusal, may_pass) in refusals {
            for keep_the_card in [false, true] {
                let mut tried = Vec::new();
                let auto = EncoderChoice::Auto;
                let chosen = try_capture_route(auto, Some(&output), keep_the_card, |choice| {
                    tried.push(choice);
                    if choice == preferred {
                        return Err(refusal());
                    }
                    Ok(choice)
                });
                if keep_the_card && may_pass {
                    assert_eq!(chosen.expect_err("kept").to_string(), refusal().to_string());
                    assert_eq!(tried, [preferred]);
                } else {
                    assert_eq!(chosen.expect("fallback"), auto);
                    assert_eq!(tried, [preferred, auto]);
                }
            }
        }
        let chosen = try_capture_route(EncoderChoice::Auto, Some(&output), false, Ok);
        assert_eq!(chosen.expect("available"), preferred);
    }

    fn too_fast() -> EngineError {
        EngineError::OutputUnsupported {
            codec: VideoCodec::Av1,
            width: 2560,
            height: 1440,
            fps: 240,
        }
    }

    fn encoder(card: Option<&AdapterInfo>, codec: VideoCodec, works: bool) -> EncoderInfo {
        EncoderInfo {
            adapter: card.cloned(),
            name: String::new(),
            description: String::new(),
            codec,
            hardware: card.is_some(),
            failure: (!works).then(|| "refused".into()),
        }
    }

    #[test]
    fn a_codec_the_default_card_lacks_is_left_to_the_card_that_makes_it() {
        let other = display();
        let mut default = display();
        default.id.device += 1;
        default.is_default = true;
        let (h264, av1) = (VideoCodec::H264, VideoCodec::Av1);
        let on = |card, codec| encoder(Some(card), codec, true);
        let processor = encoder(None, av1, true);
        let list = [on(&default, h264), processor.clone(), on(&other, av1)];
        assert_eq!(stand_in(&list, av1), Some(&other));
        assert_eq!(stand_in(&list, h264), None, "the default card makes it");
        assert_eq!(stand_in(&list, VideoCodec::Hevc), None, "no card makes it");
        let refused = [on(&default, h264), encoder(Some(&other), av1, false)];
        assert_eq!(stand_in(&refused, av1), None);
        let no_default = [processor, on(&other, av1)];
        assert_eq!(stand_in(&no_default, av1), None, "the processor makes it");
    }

    #[test]
    fn only_a_codec_missing_in_automatic_goes_to_another_card() {
        let missing = || EngineError::CodecUnavailable(VideoCodec::Av1);
        let run = |choice, first: Result<&'static str>, card: Option<AdapterInfo>| {
            or_on_a_stand_in(choice, first, || card, |_| Ok("other card"))
        };
        let auto = EncoderChoice::Auto;
        let moved = run(auto, Err(missing()), Some(display()));
        assert_eq!(moved.expect("other card"), "other card");
        let opened = run(auto, Ok("default"), Some(display()));
        assert_eq!(opened.expect("default"), "default");
        let nowhere = run(auto, Err(missing()), None);
        assert!(matches!(nowhere, Err(EngineError::CodecUnavailable(_))));
        let too_much = run(auto, Err(too_fast()), Some(display()));
        assert!(matches!(
            too_much,
            Err(EngineError::OutputUnsupported { .. })
        ));
        for chosen in [EncoderChoice::Hardware, EncoderChoice::Device(display().id)] {
            let kept = run(chosen, Err(missing()), Some(display()));
            assert!(matches!(kept, Err(EngineError::CodecUnavailable(_))));
        }
    }

    #[test]
    fn a_card_that_lacks_the_codec_does_not_hide_why_the_other_refused() {
        let output = display();
        let told = |second: fn() -> EngineError| {
            let tried = try_capture_route(EncoderChoice::Auto, Some(&output), false, |choice| {
                Err::<(), _>(match choice {
                    EncoderChoice::Auto => second(),
                    _ => too_fast(),
                })
            });
            tried.expect_err("refused twice").to_string()
        };
        for lacking in [
            (|| EngineError::CodecUnavailable(VideoCodec::Av1)) as fn() -> EngineError,
            || EngineError::NoHardwareEncoder,
            || EngineError::NoVideoEncoder,
        ] {
            assert_eq!(told(lacking), too_fast().to_string());
        }
        let stopped = || EngineError::VideoCaptureStopped;
        assert_eq!(told(stopped), stopped().to_string());
    }

    #[test]
    fn a_screen_card_without_any_encoder_does_not_hide_the_missing_codec() {
        let output = display();
        let tried = try_capture_route(EncoderChoice::Auto, Some(&output), false, |choice| {
            Err::<(), _>(match choice {
                EncoderChoice::Auto => EngineError::CodecUnavailable(VideoCodec::Av1),
                _ => EngineError::AdapterUnavailable,
            })
        });
        assert!(matches!(tried, Err(EngineError::CodecUnavailable(_))));
    }

    #[test]
    fn what_another_card_cannot_fix_is_told_at_once() {
        let output = display();
        let failures: [fn() -> EngineError; 4] = [
            || EngineError::TargetNotFound(MissingTarget::PrimaryMonitor),
            || EngineError::CapturedWindowClosed,
            || EngineError::VideoCaptureStopped,
            || EngineError::OutputTooLarge {
                codec: VideoCodec::H264,
                limit: 4096,
                width: 5120,
                height: 1440,
            },
        ];
        for failure in failures {
            let mut tried = Vec::new();
            let auto = EncoderChoice::Auto;
            let told = try_capture_route(auto, Some(&output), false, |choice| {
                tried.push(choice);
                Err::<(), _>(failure())
            });
            assert_eq!(told.expect_err("told").to_string(), failure().to_string());
            assert_eq!(tried, [EncoderChoice::Device(output.id)]);
        }
    }

    #[test]
    fn a_manual_choice_never_silently_changes_and_a_default_is_not_retried() {
        let output = display();
        let default = AdapterInfo {
            is_default: true,
            ..output.clone()
        };
        let mut other = output.id;
        other.device += 1;
        for (requested, card) in [
            (EncoderChoice::Auto, None),
            (EncoderChoice::Auto, Some(&default)),
            (EncoderChoice::Device(other), Some(&output)),
            (EncoderChoice::Cpu, Some(&output)),
            (EncoderChoice::Hardware, Some(&output)),
        ] {
            let mut tried = Vec::new();
            let result = try_capture_route(requested, card, false, |choice| -> Result<()> {
                tried.push(choice);
                Err(EngineError::AdapterUnavailable)
            });
            assert!(result.is_err());
            assert_eq!(tried, [requested]);
        }
    }
}

use super::AdapterInfo;
use crate::config::EncoderChoice;
use crate::error::{EngineError, Result};

// The replay and the recording share one capture texture, so one card has to make both.
pub(crate) fn try_capture_route<T>(
    choice: EncoderChoice,
    output: Option<&AdapterInfo>,
    keep_the_card: bool,
    mut open: impl FnMut(EncoderChoice) -> Result<T>,
) -> Result<T> {
    if choice == EncoderChoice::Auto
        && let Some(card) = output.filter(|card| !card.is_default)
    {
        match open(EncoderChoice::Device(card.id)) {
            Err(
                error @ (EngineError::AdapterUnavailable
                | EngineError::NoHardwareEncoder
                | EngineError::CodecUnavailable(_)
                | EngineError::OutputUnsupported { .. }
                | EngineError::Encoder(_)
                | EngineError::Capture(_)),
            ) if !keep_the_card => {
                tracing::warn!(%error, card = %card.name, "the graphics card of the screen cannot be used: trying the default one");
            }
            result => return result,
        }
    }
    open(choice)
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
        let refusals: [fn() -> EngineError; 6] = [
            || EngineError::AdapterUnavailable,
            || EngineError::NoHardwareEncoder,
            || EngineError::CodecUnavailable(VideoCodec::Av1),
            || EngineError::Encoder("refused".into()),
            || EngineError::Capture("refused".into()),
            || EngineError::OutputUnsupported {
                codec: VideoCodec::H264,
                width: 2560,
                height: 1440,
                fps: 240,
            },
        ];
        for refusal in refusals {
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
                if keep_the_card {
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

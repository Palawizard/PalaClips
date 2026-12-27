//! Choose a device for one capture session without changing the saved preference.
use super::AdapterInfo;
use crate::config::EncoderChoice;
use crate::error::{EngineError, Result};

// Both outputs share the first capture texture. A preferred card must work
// for the whole session. Manual choices never pass through the fallback.
pub(crate) fn try_capture_route<T>(
    choice: EncoderChoice,
    output: Option<&AdapterInfo>,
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
            ) => {
                tracing::debug!(%error, "display adapter unavailable, trying the default")
            }
            result => return result,
        }
    }
    open(choice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AdapterId, AdapterLocation};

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
        let mut tried = Vec::new();
        let chosen = try_capture_route(EncoderChoice::Auto, Some(&output), |choice| {
            tried.push(choice);
            if choice == preferred {
                return Err(EngineError::AdapterUnavailable);
            }
            Ok(choice)
        });
        assert_eq!(chosen.expect("fallback"), EncoderChoice::Auto);
        assert_eq!(tried, [preferred, EncoderChoice::Auto]);
        let chosen = try_capture_route(EncoderChoice::Auto, Some(&output), Ok);
        assert_eq!(chosen.expect("available"), preferred);
    }

    #[test]
    fn changing_the_card_cannot_fix_a_missing_capture_target() {
        use crate::error::MissingTarget;
        let output = display();
        let failure = try_capture_route(EncoderChoice::Auto, Some(&output), |choice| {
            assert_eq!(choice, EncoderChoice::Device(output.id));
            Err::<(), _>(EngineError::TargetNotFound(MissingTarget::PrimaryMonitor))
        });
        assert!(matches!(failure, Err(EngineError::TargetNotFound(_))));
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
            let result = try_capture_route(requested, card, |choice| -> Result<()> {
                tried.push(choice);
                Err(EngineError::AdapterUnavailable)
            });
            assert!(result.is_err());
            assert_eq!(tried, [requested]);
        }
    }
}

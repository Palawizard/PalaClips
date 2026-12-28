use super::Pipeline;
use crate::capture::{VideoCapture, WhenRefused, output_card, target_size};
use crate::config::{EncoderChoice, EngineConfig, VideoSettings};
use crate::encode::{
    AdapterInfo, EncoderInfo, Size, card_name, output_size, try_capture_route, try_on_card,
    working_encoder,
};
use crate::error::{EngineError, Result};
use crate::events::{ALERT_REPLAY_CPU, EngineEvent, Localized, Severity};

pub(super) struct Opened {
    pub(super) capture: VideoCapture,
    pub(super) encoder: EncoderInfo,
    pub(super) active: EncoderChoice,
    // The screen is shown by another card than the default one of Windows.
    pub(super) two_cards: bool,
    pub(super) alert: Option<EngineEvent>,
}

impl Opened {
    pub(super) fn card(&self) -> String {
        card_name(self.active).unwrap_or_else(|| "unknown".into())
    }
}

pub(super) fn open_capture(config: &EngineConfig, keep_the_card: bool) -> Result<Opened> {
    let saved = config.video.encoder;
    let output = card_of_the_screen(config, keep_the_card)?;
    let mut refused = None;
    let mut opened = try_capture_route(saved, output.as_ref(), keep_the_card, |choice| {
        let shown_by = output.as_ref().filter(|_| choice != saved);
        open_on(config, choice, shown_by).inspect_err(|error| refused = Some(error.localized()))
    })?;
    opened.two_cards = output.is_some();
    opened.alert = refused
        .filter(|_| opened.active == EncoderChoice::Cpu)
        .map(processor_takes_over);
    Ok(opened)
}

fn open_on(
    config: &EngineConfig,
    choice: EncoderChoice,
    shown_by: Option<&AdapterInfo>,
) -> Result<Opened> {
    let video = VideoSettings {
        encoder: choice,
        ..config.video.clone()
    };
    let mut encoder = working_encoder(video.codec, choice)?;
    if let Some(card) = shown_by {
        if config.records_separately() {
            unless_the_other_does(try_recording(config, choice), || {
                try_both(config, EncoderChoice::Hardware)
            })?;
        }
        encoder.adapter = Some(card.clone());
    }
    crate::capture::set_gpu_priority(video.gpu_priority);
    let when_refused = if shown_by.is_some() {
        WhenRefused::Fail
    } else {
        WhenRefused::TakeItsScreen
    };
    let capture = VideoCapture::start(&config.capture, &video, &encoder.name, when_refused)?;
    Ok(Opened {
        capture,
        active: used(choice, encoder.hardware),
        encoder,
        two_cards: false,
        alert: None,
    })
}

// A recording no card makes beside the replay goes to the processor once it starts, and says so.
fn unless_the_other_does(
    recording: Result<()>,
    other_card: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let Err(refused) = recording else {
        return Ok(());
    };
    match other_card() {
        Ok(()) => Err(refused),
        Err(error) => {
            tracing::warn!(%refused, %error, "no graphics card makes the replay and the recording");
            Ok(())
        }
    }
}

fn processor_takes_over(reason: Localized) -> EngineEvent {
    let text = Localized::new(ALERT_REPLAY_CPU).with("reason", reason);
    EngineEvent::Alert {
        severity: Severity::Warning,
        text,
        message:
            "The graphics card of the screen refused the video: the processor encodes the replay."
                .into(),
    }
}

fn card_of_the_screen(config: &EngineConfig, keep_the_card: bool) -> Result<Option<AdapterInfo>> {
    if config.video.encoder != EncoderChoice::Auto {
        return Ok(None);
    }
    match output_card(&config.capture) {
        Ok(card) => Ok(Some(card).filter(|card| !card.is_default)),
        Err(reason) => {
            tracing::warn!(reason, keep_the_card, "graphics card of the screen unknown");
            if keep_the_card {
                return Err(EngineError::AdapterUnavailable);
            }
            Ok(None)
        }
    }
}

fn used(choice: EncoderChoice, hardware: bool) -> EncoderChoice {
    match choice {
        EncoderChoice::Auto if hardware => EncoderChoice::Hardware,
        EncoderChoice::Auto => EncoderChoice::Cpu,
        _ => choice,
    }
}

fn try_recording(config: &EngineConfig, choice: EncoderChoice) -> Result<()> {
    try_video(config, choice, &config.record_video())
}

fn try_both(config: &EngineConfig, choice: EncoderChoice) -> Result<()> {
    try_video(config, choice, &config.video)?;
    try_recording(config, choice)
}

fn try_video(config: &EngineConfig, choice: EncoderChoice, video: &VideoSettings) -> Result<()> {
    let (width, height) = target_size(&config.capture)?;
    let size = output_size(Size::new(width, height), video.resolution);
    try_on_card(video.codec, choice, size, video.fps)
}

impl Pipeline {
    pub(in crate::engine) fn on_the_screen_card(&self) -> bool {
        self.two_cards && matches!(self.active, EncoderChoice::Device(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AdapterId, AdapterLocation, VideoCodec};

    #[test]
    fn what_makes_the_video_is_never_told_as_automatic() {
        let card = EncoderChoice::Device(AdapterId {
            vendor: 1,
            device: 2,
            subsystem: 3,
            location: AdapterLocation::Pci([1, 0, 0]),
        });
        for (choice, hardware, told) in [
            (EncoderChoice::Auto, true, EncoderChoice::Hardware),
            (EncoderChoice::Auto, false, EncoderChoice::Cpu),
            (EncoderChoice::Cpu, false, EncoderChoice::Cpu),
            (EncoderChoice::Hardware, true, EncoderChoice::Hardware),
            (card, true, card),
        ] {
            assert_eq!(used(choice, hardware), told);
        }
    }

    #[test]
    fn a_recording_only_moves_the_replay_to_a_card_that_makes_both() {
        let refused = || EngineError::CodecUnavailable(VideoCodec::Av1);
        assert!(unless_the_other_does(Ok(()), || panic!("not asked")).is_ok());
        let moved = unless_the_other_does(Err(refused()), || Ok(()));
        assert!(matches!(moved, Err(EngineError::CodecUnavailable(_))));
        let stays = unless_the_other_does(Err(refused()), || Err(EngineError::NoHardwareEncoder));
        assert!(stays.is_ok());
    }
}

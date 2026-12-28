use super::Pipeline;
use crate::capture::{VideoCapture, WhenRefused, output_card, target_size};
use crate::config::{EncoderChoice, EngineConfig, VideoSettings};
use crate::encode::{
    AdapterInfo, EncoderInfo, Size, card_name, output_size, try_capture_route, try_on_card,
    working_encoder,
};
use crate::error::Result;

pub(super) struct Opened {
    pub(super) capture: VideoCapture,
    pub(super) encoder: EncoderInfo,
    pub(super) active: EncoderChoice,
    // The screen is shown by another card than the default one of Windows.
    pub(super) two_cards: bool,
}

impl Opened {
    pub(super) fn card(&self) -> String {
        card_name(self.active).unwrap_or_else(|| "unknown".into())
    }
}

pub(super) fn open_capture(config: &EngineConfig, keep_the_card: bool) -> Result<Opened> {
    let saved = config.video.encoder;
    let output = card_of_the_screen(config);
    try_capture_route(saved, output.as_ref(), keep_the_card, |choice| {
        let video = VideoSettings {
            encoder: choice,
            ..config.video.clone()
        };
        let mut encoder = working_encoder(video.codec, choice)?;
        let on_the_screen_card = choice != saved;
        if on_the_screen_card {
            if config.records_separately() {
                try_recording(config, choice)?;
            }
            encoder.adapter.clone_from(&output);
        }
        crate::capture::set_gpu_priority(video.gpu_priority);
        let when_refused = if on_the_screen_card {
            WhenRefused::Fail
        } else {
            WhenRefused::TakeItsScreen
        };
        let capture = VideoCapture::start(&config.capture, &video, &encoder.name, when_refused)?;
        Ok(Opened {
            capture,
            active: used(choice, encoder.hardware),
            encoder,
            two_cards: output.is_some(),
        })
    })
}

fn card_of_the_screen(config: &EngineConfig) -> Option<AdapterInfo> {
    if config.video.encoder != EncoderChoice::Auto {
        return None;
    }
    match output_card(&config.capture) {
        Ok(card) => Some(card).filter(|card| !card.is_default),
        Err(reason) => {
            tracing::warn!(
                reason,
                "graphics card of the screen unknown: the default one is used"
            );
            None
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
    let record = config.record_video();
    let (width, height) = target_size(&config.capture)?;
    let size = output_size(Size::new(width, height), record.resolution);
    try_on_card(record.codec, choice, size, record.fps)
}

impl Pipeline {
    // Automatic: a card that makes the replay but not the recording leaves its place to the other.
    pub(in crate::engine) fn can_record(&self, config: &EngineConfig) -> bool {
        if !self.two_cards || !config.records_separately() {
            return true;
        }
        try_recording(config, self.active)
            .inspect_err(|error| tracing::info!(%error, "recording settings refused by this card"))
            .is_ok()
    }

    pub(in crate::engine) fn on_the_screen_card(&self) -> bool {
        self.two_cards && matches!(self.active, EncoderChoice::Device(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AdapterId, AdapterLocation};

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
}

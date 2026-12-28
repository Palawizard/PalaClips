use super::Pipeline;
use crate::capture::{VideoCapture, output_card, target_size};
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
    let mut only_the_recording = None;
    let opened = try_capture_route(saved, output.as_ref(), keep_the_card, |choice| {
        let shown_by = output.as_ref().filter(|_| choice != saved);
        if shown_by.is_some() {
            let accepts = |choice, video: &VideoSettings| try_video(config, choice, video);
            unless_the_other_makes_both(config, choice, accepts)
                .inspect_err(|_| only_the_recording = Some(choice))?;
        }
        open_on(config, choice, shown_by).inspect_err(|error| refused = Some(error.localized()))
    });
    let mut opened = match (opened, only_the_recording) {
        (Err(error), Some(card)) => {
            tracing::warn!(%error, "back to the card of the screen, for the replay alone");
            open_on(config, card, output.as_ref()).map_err(|_| error)?
        }
        (opened, _) => opened?,
    };
    opened.two_cards = output.is_some();
    opened.alert = processor_takes_over(refused, opened.active);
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
        encoder.adapter = Some(card.clone());
    }
    crate::capture::set_gpu_priority(video.gpu_priority);
    let capture = VideoCapture::start(&config.capture, &video, &encoder.name)?;
    Ok(Opened {
        capture,
        active: used(choice, encoder.hardware),
        encoder,
        two_cards: false,
        alert: None,
    })
}

// A recording no card makes beside the replay goes to the processor once it starts, and says so.
fn unless_the_other_makes_both(
    config: &EngineConfig,
    choice: EncoderChoice,
    mut accepts: impl FnMut(EncoderChoice, &VideoSettings) -> Result<()>,
) -> Result<()> {
    if !config.records_separately() {
        return Ok(());
    }
    let recording = config.record_video();
    let Err(refused) = accepts(choice, &recording) else {
        return Ok(());
    };
    let other = EncoderChoice::Hardware;
    match accepts(other, &config.video).and_then(|()| accepts(other, &recording)) {
        Ok(()) => Err(refused),
        Err(error) => {
            tracing::warn!(%refused, %error, "no graphics card makes the replay and the recording");
            Ok(())
        }
    }
}

fn processor_takes_over(refused: Option<Localized>, active: EncoderChoice) -> Option<EngineEvent> {
    let reason = refused.filter(|_| active == EncoderChoice::Cpu)?;
    let message = "The graphics card of the screen refused the video: the processor encodes it.";
    Some(EngineEvent::Alert {
        severity: Severity::Warning,
        text: Localized::new(ALERT_REPLAY_CPU).with("reason", reason),
        message: message.into(),
    })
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
    use crate::config::{AdapterId, AdapterLocation, RecordVideo, VideoCodec};

    #[test]
    fn what_makes_the_video_is_never_told_as_automatic() {
        let card = screen_card();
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

    fn screen_card() -> EncoderChoice {
        EncoderChoice::Device(AdapterId {
            vendor: 1,
            device: 2,
            subsystem: 3,
            location: AdapterLocation::Pci([1, 0, 0]),
        })
    }

    // What was asked, and whether the replay leaves the card of the screen.
    fn asked(own: bool, made: &[(EncoderChoice, VideoCodec)]) -> (Vec<(bool, VideoCodec)>, bool) {
        let mut config = EngineConfig::default();
        config.video.codec = VideoCodec::Hevc;
        config.record.video = own.then(|| RecordVideo {
            codec: VideoCodec::H264,
            ..RecordVideo::from_video(&config.video)
        });
        let mut asked = Vec::new();
        let left = unless_the_other_makes_both(&config, screen_card(), |choice, video| {
            asked.push((choice == screen_card(), video.codec));
            if made.contains(&(choice, video.codec)) {
                Ok(())
            } else {
                Err(EngineError::CodecUnavailable(video.codec))
            }
        });
        (asked, left.is_err())
    }

    #[test]
    fn a_recording_only_moves_the_replay_to_a_card_that_makes_both() {
        let (hevc, h264) = (VideoCodec::Hevc, VideoCodec::H264);
        let other = EncoderChoice::Hardware;
        assert_eq!(asked(false, &[]), (vec![], false));
        let alone = asked(true, &[(screen_card(), h264)]);
        assert_eq!(alone, (vec![(true, h264)], false));
        let all = vec![(true, h264), (false, hevc), (false, h264)];
        let both = asked(true, &[(other, hevc), (other, h264)]);
        assert_eq!(both, (all.clone(), true));
        assert_eq!(asked(true, &[(other, hevc)]), (all.clone(), false));
        let without_the_replay = asked(true, &[(other, h264)]);
        assert_eq!(without_the_replay, (all[..2].to_vec(), false));
    }

    #[test]
    fn the_alert_only_comes_when_a_refused_video_ends_on_the_processor() {
        let refused = || Some(EngineError::NoHardwareEncoder.localized());
        let told = processor_takes_over(refused(), EncoderChoice::Cpu);
        let Some(EngineEvent::Alert { text, .. }) = told else {
            panic!("no alert");
        };
        assert_eq!(text.code, ALERT_REPLAY_CPU);
        assert_eq!(text.params["reason"]["code"], "no_hardware_encoder");
        assert!(processor_takes_over(None, EncoderChoice::Cpu).is_none());
        for active in [EncoderChoice::Hardware, screen_card()] {
            assert!(processor_takes_over(refused(), active).is_none());
        }
    }
}

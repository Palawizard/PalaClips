use super::Pipeline;
use crate::capture::{VideoCapture, output_card, target_size};
use crate::config::{EncoderChoice, EngineConfig, VideoSettings};
use crate::encode::{
    AdapterInfo, EncoderInfo, Size, capture_encoders, card_name, or_on_a_stand_in, output_size,
    stand_in, try_capture_route, try_on_card, working_encoder,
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
    let output = card_of_the_screen(config, keep_the_card)?;
    let accepts = |choice, video: &VideoSettings| try_video(config, choice, video);
    let open = |shown_by: Option<&AdapterInfo>| {
        open_on_a_card(config, shown_by, keep_the_card, accepts, |choice, card| {
            open_on(config, choice, card)
        })
    };
    let other_card = || {
        let encoders = capture_encoders()
            .inspect_err(|error| tracing::warn!(%error, "encoders of the other cards unknown"))
            .ok()?;
        stand_in(&encoders, config.video.codec).cloned()
    };
    let first = open(output.as_ref());
    let (mut opened, refused) =
        or_on_a_stand_in(config.video.encoder, first, other_card, |card| {
            open(Some(card))
        })?;
    opened.two_cards = output.is_some();
    opened.alert = processor_takes_over(refused, opened.active);
    Ok(opened)
}

// Also gives why the card of the screen refused the replay, when it did.
fn open_on_a_card<T>(
    config: &EngineConfig,
    output: Option<&AdapterInfo>,
    keep_the_card: bool,
    mut accepts: impl FnMut(EncoderChoice, &VideoSettings) -> Result<()>,
    mut open: impl FnMut(EncoderChoice, Option<&AdapterInfo>) -> Result<T>,
) -> Result<(T, Option<Localized>)> {
    let saved = config.video.encoder;
    let mut refused = None;
    let mut only_the_recording = None;
    let opened = try_capture_route(saved, output, keep_the_card, |choice| {
        if choice == saved {
            // The processor must not take a replay that the card of the screen can make.
            let beside_the_recording = only_the_recording.map(|_| EncoderChoice::Hardware);
            return open(beside_the_recording.unwrap_or(saved), None);
        }
        unless_the_other_makes_both(config, choice, &mut accepts)
            .inspect_err(|_| only_the_recording = Some(choice))?;
        open(choice, output).inspect_err(|error| refused = Some(told(saved, error)))
    });
    let opened = match (opened, only_the_recording) {
        (Err(error), Some(card)) => {
            tracing::warn!(%error, "back to the card of the screen, for the replay alone");
            open(card, output)?
        }
        (opened, _) => opened?,
    };
    Ok((opened, refused))
}

// "The selected card is unavailable" would name a choice nobody made in automatic mode.
pub(super) fn told(wanted: EncoderChoice, error: &EngineError) -> Localized {
    match (wanted, error) {
        (EncoderChoice::Auto, EngineError::AdapterUnavailable) => {
            EngineError::NoHardwareEncoder.localized()
        }
        (_, error) => error.localized(),
    }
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
    use crate::config::{AdapterId, AdapterLocation, CaptureTarget, RecordVideo, VideoCodec};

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

    fn shown_by() -> AdapterInfo {
        let EncoderChoice::Device(id) = screen_card() else {
            unreachable!()
        };
        AdapterInfo {
            id,
            name: "Screen".into(),
            is_default: false,
        }
    }

    // What was opened, in order, and the outcome. The recording is H.264, the replay HEVC.
    fn opened(
        accepted: &[(EncoderChoice, VideoCodec)],
        opens: &[EncoderChoice],
    ) -> (
        Vec<EncoderChoice>,
        Result<(EncoderChoice, Option<Localized>)>,
    ) {
        let mut config = EngineConfig::default();
        config.video.encoder = EncoderChoice::Auto;
        config.video.codec = VideoCodec::Hevc;
        config.record.video = Some(RecordVideo {
            codec: VideoCodec::H264,
            ..RecordVideo::from_video(&config.video)
        });
        let card = shown_by();
        let mut tried = Vec::new();
        let accepts = |choice, video: &VideoSettings| {
            let made = accepted.contains(&(choice, video.codec));
            made.then_some(())
                .ok_or(EngineError::CodecUnavailable(video.codec))
        };
        let outcome = open_on_a_card(&config, Some(&card), false, accepts, |choice, shown_by| {
            assert_eq!(shown_by.is_some(), choice == screen_card());
            tried.push(choice);
            let refused = match choice {
                EncoderChoice::Device(_) => EngineError::AdapterUnavailable,
                _ => EngineError::NoHardwareEncoder,
            };
            opens.contains(&choice).then_some(choice).ok_or(refused)
        });
        (tried, outcome)
    }

    #[test]
    fn a_replay_left_for_the_recording_comes_back_when_the_other_card_does_not_open() {
        let (screen, other) = (screen_card(), EncoderChoice::Hardware);
        let both_elsewhere = [(other, VideoCodec::Hevc), (other, VideoCodec::H264)];
        let (tried, moved) = opened(&both_elsewhere, &[screen, other]);
        assert_eq!(tried, [other]);
        assert_eq!(moved.expect("other card"), (other, None));
        let (tried, back) = opened(&both_elsewhere, &[screen, EncoderChoice::Auto]);
        assert_eq!(tried, [other, screen]);
        assert_eq!(back.expect("card of the screen"), (screen, None));
        let (tried, neither) = opened(&both_elsewhere, &[]);
        assert_eq!(tried, [other, screen]);
        assert!(matches!(neither, Err(EngineError::AdapterUnavailable)));
    }

    #[test]
    fn a_replay_the_card_of_the_screen_refuses_says_why_without_naming_a_choice() {
        let (screen, auto) = (screen_card(), EncoderChoice::Auto);
        let accepted = [(screen, VideoCodec::H264)];
        let (tried, kept) = opened(&accepted, &[screen, auto]);
        assert_eq!((tried, kept.expect("kept")), (vec![screen], (screen, None)));
        let (tried, left) = opened(&accepted, &[auto]);
        assert_eq!(tried, [screen, auto]);
        let (choice, reason) = left.expect("default card");
        assert_eq!(choice, auto);
        assert_eq!(reason.expect("reason").code, "no_hardware_encoder");
    }

    #[test]
    fn a_screen_that_cannot_be_read_only_holds_a_replay_that_keeps_its_card() {
        let mut config = EngineConfig::default();
        config.video.encoder = EncoderChoice::Auto;
        config.capture = CaptureTarget::Window {
            exe_name: "no-such-program.exe".into(),
            title_hint: None,
        };
        assert!(matches!(card_of_the_screen(&config, false), Ok(None)));
        let kept = card_of_the_screen(&config, true);
        assert!(matches!(kept, Err(EngineError::AdapterUnavailable)));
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

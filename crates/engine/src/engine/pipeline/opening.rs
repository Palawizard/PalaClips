use super::Pipeline;
use crate::capture::{VideoCapture, output_card, target_size};
use crate::config::{EncoderChoice, EngineConfig, VideoCodec, VideoSettings};
use crate::encode::{
    AdapterInfo, EncoderInfo, Size, capture_encoders, card_name, or_on_a_stand_in, output_size,
    stand_in, tell_failures, try_capture_route, try_on_card, working_encoder,
};
use crate::error::{EngineError, Result};
use crate::events::{ALERT_REPLAY_CPU, EngineEvent, Localized, Severity};

pub(super) struct Opened {
    pub(super) capture: VideoCapture,
    pub(super) encoder: EncoderInfo,
    pub(super) active: EncoderChoice,
    // The card was found by PalaClips, not chosen in the settings.
    pub(super) automatic: bool,
    pub(super) alert: Option<EngineEvent>,
}

impl Opened {
    pub(super) fn card(&self) -> String {
        card_name(self.active).unwrap_or_else(|| "unknown".into())
    }
}

pub(super) fn open_capture(config: &EngineConfig, keep_the_card: bool) -> Result<Opened> {
    let codec = config.video.codec;
    let screen = card_of_the_screen(config, keep_the_card, || {
        working_encoder(codec, EncoderChoice::Hardware).err()
    });
    let accepts = |choice, video: &VideoSettings| try_video(config, choice, video);
    let open = |choice, card: Option<&AdapterInfo>| open_on(config, choice, card);
    let (mut opened, refused) =
        open_on_some_card(config, screen, keep_the_card, accepts, open, || {
            other_card(codec)
        })?;
    opened.alert = processor_takes_over(refused, opened.active);
    Ok(opened)
}

fn other_card(codec: VideoCodec) -> Option<AdapterInfo> {
    let encoders = capture_encoders()
        .inspect_err(|error| tracing::warn!(%error, "encoders of the other cards unknown"))
        .ok()?;
    let card = stand_in(&encoders, codec).cloned();
    if card.is_none() {
        let broken = |e: &&EncoderInfo| e.hardware && e.codec == codec && !e.is_available();
        tell_failures(encoders.iter().filter(broken));
    }
    card
}

fn open_on_some_card<T>(
    config: &EngineConfig,
    screen: Result<Option<AdapterInfo>>,
    keep_the_card: bool,
    mut accepts: impl FnMut(EncoderChoice, &VideoSettings) -> Result<()>,
    mut open: impl FnMut(EncoderChoice, Option<&AdapterInfo>) -> Result<T>,
    other_card: impl FnOnce() -> Option<AdapterInfo>,
) -> Result<(T, Option<Localized>)> {
    let first = screen.and_then(|card| {
        open_on_a_card(
            config,
            card.as_ref(),
            keep_the_card,
            &mut accepts,
            &mut open,
        )
    });
    or_on_a_stand_in(config.video.encoder, first, other_card, |card| {
        open_on_a_card(config, Some(card), keep_the_card, accepts, open)
    })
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
            // The processor must not take a replay that a card can make, or made before a cut.
            let on_a_card = only_the_recording.is_some() || keep_the_card;
            let default = match saved {
                EncoderChoice::Auto if on_a_card => EncoderChoice::Hardware,
                _ => saved,
            };
            return open(default, None);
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
        automatic: config.video.encoder == EncoderChoice::Auto,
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

fn card_of_the_screen(
    config: &EngineConfig,
    keep_the_card: bool,
    default_refuses: impl FnOnce() -> Option<EngineError>,
) -> Result<Option<AdapterInfo>> {
    if config.video.encoder != EncoderChoice::Auto {
        return Ok(None);
    }
    match output_card(&config.capture) {
        Ok(card) => Ok(Some(card).filter(|card| !card.is_default)),
        Err(reason) => {
            tracing::warn!(reason, keep_the_card, "graphics card of the screen unknown");
            if !keep_the_card {
                return Ok(None);
            }
            // A codec the default card lacks has its own card, whatever the screen.
            Err(default_refuses()
                .filter(|error| matches!(error, EngineError::CodecUnavailable(_)))
                .unwrap_or(EngineError::AdapterUnavailable))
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
    pub(in crate::engine) fn on_another_card(&self) -> bool {
        self.automatic && matches!(self.active, EncoderChoice::Device(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AdapterId, AdapterLocation, CaptureTarget, RecordVideo};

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

    // The default card makes H.264, the other one AV1 as well.
    fn opened_in_av1(
        screen: Result<Option<AdapterInfo>>,
        keep_the_card: bool,
        default_answers: bool,
    ) -> (Vec<EncoderChoice>, Result<EncoderChoice>) {
        let mut config = EngineConfig::default();
        config.video.encoder = EncoderChoice::Auto;
        config.video.codec = VideoCodec::Av1;
        let other = self::shown_by();
        let mut tried = Vec::new();
        let open = |choice, _: Option<&AdapterInfo>| {
            tried.push(choice);
            match choice {
                EncoderChoice::Device(id) if id == other.id => Ok(choice),
                EncoderChoice::Auto if !default_answers => Ok(EncoderChoice::Cpu),
                EncoderChoice::Hardware if !default_answers => Err(EngineError::NoHardwareEncoder),
                _ => Err(EngineError::CodecUnavailable(VideoCodec::Av1)),
            }
        };
        let accepts = |_, _: &VideoSettings| Ok(());
        let outcome = open_on_some_card(&config, screen, keep_the_card, accepts, open, || {
            Some(other.clone())
        });
        (tried, outcome.map(|(active, _)| active))
    }

    #[test]
    fn a_codec_the_default_card_lacks_opens_on_the_one_that_makes_it() {
        let (other, auto) = (screen_card(), EncoderChoice::Auto);
        let (tried, opened) = opened_in_av1(Ok(None), false, true);
        assert_eq!((tried, opened.expect("opened")), (vec![auto, other], other));
        let mut card = shown_by();
        card.id.device += 1;
        let third = EncoderChoice::Device(card.id);
        let (tried, opened) = opened_in_av1(Ok(Some(card)), false, true);
        assert_eq!(tried, [third, auto, other]);
        assert_eq!(opened.expect("opened"), other);
    }

    #[test]
    fn a_replay_that_was_on_another_card_waits_for_it_before_the_processor() {
        let (other, hardware) = (screen_card(), EncoderChoice::Hardware);
        let (tried, waiting) = opened_in_av1(Ok(None), true, false);
        assert_eq!(tried, [hardware]);
        assert!(matches!(waiting, Err(EngineError::NoHardwareEncoder)));
        let (tried, back) = opened_in_av1(Ok(None), true, true);
        assert_eq!((tried, back.expect("back")), (vec![hardware, other], other));
        let (tried, last) = opened_in_av1(Ok(None), false, false);
        assert_eq!(tried, [EncoderChoice::Auto]);
        assert_eq!(last.expect("last try"), EncoderChoice::Cpu);
    }

    #[test]
    fn a_replay_on_another_card_is_back_at_once_when_the_screen_cannot_be_read() {
        let missing = || EngineError::CodecUnavailable(VideoCodec::Av1);
        let (tried, back) = opened_in_av1(Err(missing()), true, true);
        assert_eq!(tried, [screen_card()]);
        assert_eq!(back.expect("back"), screen_card());
        let (tried, waiting) = opened_in_av1(Err(EngineError::AdapterUnavailable), true, true);
        assert_eq!(tried, []);
        assert!(matches!(waiting, Err(EngineError::AdapterUnavailable)));
    }

    #[test]
    fn a_screen_that_cannot_be_read_only_holds_a_replay_that_keeps_its_card() {
        let mut config = EngineConfig::default();
        config.video.encoder = EncoderChoice::Auto;
        config.capture = CaptureTarget::Window {
            exe_name: "no-such-program.exe".into(),
            title_hint: None,
        };
        let free = card_of_the_screen(&config, false, || unreachable!());
        assert!(matches!(free, Ok(None)));
        let kept = |refusal| card_of_the_screen(&config, true, || refusal);
        for silent in [None, Some(EngineError::NoHardwareEncoder)] {
            assert!(matches!(kept(silent), Err(EngineError::AdapterUnavailable)));
        }
        let lacking = kept(Some(EngineError::CodecUnavailable(VideoCodec::Av1)));
        assert!(matches!(lacking, Err(EngineError::CodecUnavailable(_))));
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

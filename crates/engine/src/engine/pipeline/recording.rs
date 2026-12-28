use crossbeam_channel::Sender;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::ffi::AV_PKT_FLAG_KEY;

use super::opening::told;
use super::{PendingRecord, Pipeline, RecordOutput};
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::config::{EncoderChoice, EngineConfig, VideoSettings};
use crate::encode::{EncoderInfo, working_encoder};
use crate::engine::tracks::titled;
use crate::error::{EngineError, Result};
use crate::events::{EngineEvent, Localized, Severity, tell};
use crate::mux::MuxStream;
use crate::record::{LivePacket, RecordLayout, RecordTarget, Recorder};
use crate::replay::{ReplayPacket, TimedPacket, plan_clip};

// The second encoding reads the images of the first: it stays on its card.
fn second_choice(wanted: EncoderChoice, running: &EncoderInfo) -> EncoderChoice {
    match &running.adapter {
        _ if wanted != EncoderChoice::Auto => wanted,
        Some(card) => EncoderChoice::Device(card.id),
        // Left on automatic, a card out of encoders would give way to the processor in silence.
        None if running.hardware => EncoderChoice::Hardware,
        None => wanted,
    }
}

fn processor_records(wanted: EncoderChoice, error: &EngineError) -> EngineEvent {
    let message =
        "The graphics card refused a second encoding: the processor encodes the recording.";
    EngineEvent::Alert {
        severity: Severity::Warning,
        text: Localized::new("record_encoder_cpu").with("reason", told(wanted, error)),
        message: message.into(),
    }
}

impl Pipeline {
    pub(in crate::engine) fn request_separate_recording(
        &mut self,
        target: RecordTarget,
        config: &EngineConfig,
        events: &Sender<EngineEvent>,
    ) -> Result<()> {
        let settings = config.record_video();
        let opened = self
            .encoder_for(&settings)
            .and_then(|encoder| self.capture.add_output(&settings, &encoder));
        let output = match opened {
            Ok(output) => output,
            Err(error) if settings.encoder != EncoderChoice::Cpu => {
                tracing::warn!(%error, "second encoding refused by the graphics card: the processor records");
                let cpu = VideoSettings {
                    encoder: EncoderChoice::Cpu,
                    ..settings
                };
                let encoder = self.encoder_for(&cpu)?;
                let output = self.capture.add_output(&cpu, &encoder)?;
                tell(events, processor_records(settings.encoder, &error));
                output
            }
            Err(error) => return Err(error),
        };
        let stream = output.stream().clone();
        let mut layout = self.record_layout(config);
        layout.specs[0] = MuxStream {
            codec_parameters: stream.codec_parameters.clone(),
            time_base: stream.time_base,
            frame_rate: Some(stream.fps),
            title: None,
        };
        layout.time_bases[0] = stream.time_base;
        layout.frame = Hns(HNS_PER_SECOND / i64::from(stream.fps));
        tracing::info!(
            width = stream.size.width,
            height = stream.size.height,
            fps = stream.fps,
            "recording in its own quality: second encoding"
        );
        self.record_output = Some(RecordOutput {
            output,
            time_base: stream.time_base,
            pending: Some(PendingRecord {
                target,
                layout,
                events: events.clone(),
            }),
        });
        Ok(())
    }

    fn encoder_for(&self, video: &VideoSettings) -> Result<String> {
        let running = &self.encoder;
        let on_card = video.encoder != EncoderChoice::Cpu;
        if running.codec == video.codec && running.hardware == on_card {
            return Ok(running.name.clone());
        }
        let choice = second_choice(video.encoder, running);
        Ok(working_encoder(video.codec, choice)?.name)
    }

    pub(super) fn store_record(&mut self, packet: AVPacket) -> Result<()> {
        let Some(record) = self.record_output.as_mut() else {
            return Ok(());
        };
        let pts = Hns((i128::from(packet.pts)
            * i128::from(HNS_PER_SECOND)
            * i128::from(record.time_base.num)
            / i128::from(record.time_base.den)) as i64);
        let keyframe = packet.flags & AV_PKT_FLAG_KEY as i32 != 0;
        if let Some(recorder) = &self.recorder {
            recorder.send(LivePacket {
                stream: 0,
                pts,
                keyframe,
                packet,
            });
            return Ok(());
        }
        if keyframe && let Some(pending) = record.pending.take() {
            self.recorder = Some(self.spawn_separate_recorder(pending, pts, packet)?);
        }
        Ok(())
    }

    fn spawn_separate_recorder(
        &mut self,
        pending: PendingRecord,
        start: Hns,
        first: AVPacket,
    ) -> Result<Recorder> {
        if let Some(spool) = self.spool.as_mut() {
            spool.flush()?;
        }
        let mut backlog = vec![(start, 0, ReplayPacket::in_ram(first, start, true))];
        for (index, ring) in self.rings.iter().enumerate().skip(1) {
            for packet in ring.iter_from(ring.index_at_or_before(start)) {
                backlog.push((packet.pts(), index, packet.share()?));
            }
        }
        backlog.sort_by_key(|(pts, stream, _)| (*pts, *stream));
        Recorder::start(
            pending.target,
            pending.layout,
            start,
            backlog,
            pending.events,
        )
    }

    pub(in crate::engine) fn request_recording(
        &mut self,
        target: RecordTarget,
        config: &EngineConfig,
        replay: Option<Hns>,
        events: &Sender<EngineEvent>,
    ) -> Result<()> {
        let pending = PendingRecord {
            target,
            layout: self.record_layout(config),
            events: events.clone(),
        };
        match self.recording_start(replay) {
            Some(video_from) => self.begin_recording(pending, video_from),
            None => {
                self.pending_record = Some(pending);
                Ok(())
            }
        }
    }

    pub(super) fn recording_start(&self, replay: Option<Hns>) -> Option<usize> {
        let (video, audio) = self.rings.split_first()?;
        match replay {
            Some(duration) => {
                let frame = Hns(HNS_PER_SECOND / i64::from(self.video.fps));
                plan_clip(video, audio, duration, frame, self.sound_packet)
                    .map(|plan| plan.video_from)
            }
            None => video.start_index(video.newest()?),
        }
    }

    pub(super) fn record_layout(&self, config: &EngineConfig) -> RecordLayout {
        RecordLayout {
            specs: titled(&self.specs, config),
            time_bases: self.time_bases.clone(),
            frame: Hns(HNS_PER_SECOND / i64::from(self.video.fps)),
            audio_packet: self.sound_packet,
        }
    }

    pub(super) fn begin_recording(
        &mut self,
        pending: PendingRecord,
        video_from: usize,
    ) -> Result<()> {
        self.recorder = Some(self.spawn_recorder(pending, video_from)?);
        Ok(())
    }

    pub(super) fn spawn_recorder(
        &mut self,
        pending: PendingRecord,
        video_from: usize,
    ) -> Result<Recorder> {
        if let Some(spool) = self.spool.as_mut() {
            spool.flush()?;
        }
        let (video, audio) = self.rings.split_first().ok_or(EngineError::NoStream)?;
        let start = video.get(video_from).ok_or(EngineError::NoStream)?.pts();
        let mut backlog = Vec::new();
        for packet in video.iter_from(video_from) {
            backlog.push((packet.pts(), 0, packet.share()?));
        }
        for (index, ring) in audio.iter().enumerate() {
            for packet in ring.iter_from(ring.index_at_or_before(start)) {
                backlog.push((packet.pts(), index + 1, packet.share()?));
            }
        }
        backlog.sort_by_key(|(pts, stream, _)| (*pts, *stream));
        Recorder::start(
            pending.target,
            pending.layout,
            start,
            backlog,
            pending.events,
        )
    }

    pub(in crate::engine) fn stop_recording(&mut self) {
        self.pending_record = None;
        let record_output = self.record_output.take();
        let recorder = self.recorder.take();
        if recorder.is_none() && record_output.is_none() {
            return;
        }
        let stopped = std::thread::Builder::new()
            .name("palaclips-record-stop".into())
            .spawn(move || {
                drop(record_output);
                if let Some(recorder) = recorder {
                    recorder.stop();
                }
            });
        match stopped {
            Ok(writer) => self.writers.keep(writer),
            Err(error) => tracing::warn!(%error, "end of the recording on the engine thread"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AdapterId, AdapterLocation, VideoCodec};
    use crate::encode::AdapterInfo;

    #[test]
    fn a_second_encoding_follows_the_card_of_the_first_only_when_automatic() {
        let id = |device| AdapterId {
            vendor: 1,
            device,
            subsystem: 3,
            location: AdapterLocation::Pci([device, 0, 0]),
        };
        let running = |hardware, adapter| EncoderInfo {
            adapter,
            name: "encoder".into(),
            description: String::new(),
            codec: VideoCodec::H264,
            hardware,
            failure: None,
        };
        let screen = AdapterInfo {
            id: id(1),
            name: "Screen".into(),
            is_default: false,
        };
        let on_the_screen = running(true, Some(screen));
        let (auto, other) = (EncoderChoice::Auto, EncoderChoice::Device(id(2)));
        assert_eq!(second_choice(auto, &running(false, None)), auto);
        let on_a_card = second_choice(auto, &running(true, None));
        assert_eq!(on_a_card, EncoderChoice::Hardware);
        let followed = second_choice(auto, &on_the_screen);
        assert_eq!(followed, EncoderChoice::Device(id(1)));
        for chosen in [EncoderChoice::Cpu, EncoderChoice::Hardware, other] {
            assert_eq!(second_choice(chosen, &on_the_screen), chosen);
        }
    }

    #[test]
    fn a_recording_left_to_the_processor_only_names_a_card_that_was_chosen() {
        let chosen = EncoderChoice::Device(AdapterId {
            vendor: 1,
            device: 2,
            subsystem: 3,
            location: AdapterLocation::Pci([1, 0, 0]),
        });
        let too_many = EngineError::Encoder("no session left".into());
        for (wanted, error, reason) in [
            (
                EncoderChoice::Auto,
                &EngineError::AdapterUnavailable,
                "no_hardware_encoder",
            ),
            (
                chosen,
                &EngineError::AdapterUnavailable,
                "adapter_unavailable",
            ),
            (EncoderChoice::Auto, &too_many, "encoder_failed"),
        ] {
            let EngineEvent::Alert { text, .. } = processor_records(wanted, error) else {
                panic!("no alert");
            };
            assert_eq!(text.code, "record_encoder_cpu");
            assert_eq!(text.params["reason"]["code"], reason);
        }
    }
}

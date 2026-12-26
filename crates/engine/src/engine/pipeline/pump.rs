use std::time::Duration;

use crossbeam_channel::{Receiver, Select, Sender};
use rsmpeg::avcodec::AVPacket;
use rsmpeg::ffi::AV_PKT_FLAG_KEY;

use super::Pipeline;
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::engine::Command;
use crate::error::{EngineError, Result};
use crate::events::{EngineEvent, Localized, Severity, tell};
use crate::record::LivePacket;
use crate::replay::{ReplayPacket, share_packet};

impl Pipeline {
    pub(in crate::engine) fn pump(
        &mut self,
        commands: &Receiver<Command>,
        events: &Sender<EngineEvent>,
    ) -> Result<Option<Command>> {
        let receivers = self.receivers.clone();
        let alerts = self.alerts.clone();
        let mut select = Select::new();
        select.recv(commands);
        for receiver in &receivers {
            select.recv(receiver);
        }
        for alert in &alerts {
            select.recv(alert);
        }
        let record = self.record_output.as_ref().map(|record| {
            (
                record.output.packets().clone(),
                record.output.alerts().clone(),
            )
        });
        let record_index = 1 + receivers.len() + alerts.len();
        if let Some((packets, record_alerts)) = &record {
            select.recv(packets);
            select.recv(record_alerts);
        }
        loop {
            let now = Hns::now();
            self.awake.check(now)?;
            if let Some(ended) = self.just_ended(now) {
                return Ok(Some(ended));
            }
            self.emit_due(now, events);
            let wait = (self.next_deadline() - now).0.max(0) as u64;
            let Ok(operation) = select.select_timeout(Duration::from_nanos(wait * 100)) else {
                continue;
            };
            let index = operation.index();
            if index == 0 {
                return Ok(operation.recv(commands).ok());
            }
            if let Some((packets, record_alerts)) = &record
                && index >= record_index
            {
                if index == record_index {
                    match operation.recv(packets) {
                        Ok(packet) => self.store_record(packet)?,
                        Err(_) => return self.second_encoder_lost(events).map(Some),
                    }
                } else if let Ok(alert) = operation.recv(record_alerts) {
                    tell(events, alert);
                } else {
                    select.remove(index);
                }
                continue;
            }
            let stream = index - 1;
            if let Some(receiver) = receivers.get(stream) {
                match operation.recv(receiver) {
                    Ok(packet) => self.store(stream, packet)?,
                    Err(_) => return Err(self.stream_lost(stream)),
                }
            } else {
                match operation.recv(&alerts[stream - receivers.len()]) {
                    Ok(alert) => {
                        tell(events, alert);
                    }
                    Err(_) => select.remove(index),
                }
            }
        }
    }

    fn just_ended(&mut self, now: Hns) -> Option<Command> {
        if self
            .recorder
            .as_ref()
            .is_some_and(|recorder| !recorder.is_running())
        {
            if let Some(recorder) = self.recorder.take() {
                recorder.stop();
            }
            self.record_output = None;
            return Some(Command::RecordingEnded);
        }
        if self.post_roll_over(now) {
            self.end_post_roll();
            return Some(Command::PostRollEnded);
        }
        None
    }

    // After a sleep, the streams may end before the loop has seen it.
    pub(in crate::engine) fn second_encoder_lost(
        &mut self,
        events: &Sender<EngineEvent>,
    ) -> Result<Command> {
        self.awake.check(Hns::now())?;
        let output = self.record_output.as_mut();
        let reason = output.map_or(EngineError::VideoCaptureStopped, |record| {
            record.output.why_it_ended()
        });
        // The replay lost the same window: both are told at once.
        if matches!(reason, EngineError::CapturedWindowClosed) {
            return Err(reason);
        }
        tracing::error!(%reason, "the second encoding stopped: end of the recording");
        tell(
            events,
            EngineEvent::Alert {
                severity: Severity::Error,
                text: Localized::new("recording_failed").with("reason", reason.localized()),
                message: format!("Recording stopped: {reason}."),
            },
        );
        self.stop_recording();
        Ok(Command::RecordingEnded)
    }

    pub(in crate::engine) fn stream_lost(&mut self, stream: usize) -> EngineError {
        if let Err(asleep) = self.awake.check(Hns::now()) {
            asleep
        } else if stream == 0 {
            self.capture.why_it_ended()
        } else {
            EngineError::TrackStopped(self.specs[stream].title.clone().unwrap_or_default())
        }
    }

    fn store(&mut self, stream: usize, packet: AVPacket) -> Result<()> {
        let time_base = self.time_bases[stream];
        let pts = Hns((i128::from(packet.pts)
            * i128::from(HNS_PER_SECOND)
            * i128::from(time_base.num)
            / i128::from(time_base.den)) as i64);
        let keyframe = stream > 0 || packet.flags & AV_PKT_FLAG_KEY as i32 != 0;
        let live = match &self.recorder {
            Some(_) if stream > 0 || self.record_output.is_none() => Some(share_packet(&packet)?),
            _ => None,
        };
        let admitted = self
            .post_roll
            .as_mut()
            .is_some_and(|post_roll| post_roll.cut.admits(stream, pts));
        let post = if admitted {
            Some(share_packet(&packet)?)
        } else {
            None
        };
        let stored = match self.spool.as_mut() {
            Some(spool) => spool.store(packet, pts, keyframe)?,
            None => ReplayPacket::in_ram(packet, pts, keyframe),
        };
        self.rings[stream].push(stored);
        if let (Some(post_roll), Some(packet)) = (&self.post_roll, post) {
            post_roll.recorder.send(LivePacket {
                stream,
                pts,
                keyframe,
                packet,
            });
        }
        if let (Some(recorder), Some(packet)) = (&self.recorder, live) {
            recorder.send(LivePacket {
                stream,
                pts,
                keyframe,
                packet,
            });
        } else if stream == 0
            && keyframe
            && let Some(pending) = self.pending_record.take()
        {
            let video_from = self.rings[0].len() - 1;
            self.begin_recording(pending, video_from)?;
        }
        Ok(())
    }
}

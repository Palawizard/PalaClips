use crossbeam_channel::Sender;

use super::post_roll::POST_ROLL_GRACE;
use super::{Pipeline, STATS_INTERVAL};
use crate::audio::PeakMeter;
use crate::clock::Hns;
use crate::events::{CapturePerformance, EngineEvent};
use crate::paths;
use crate::perf::{FrameHistory, ProcessUsage};
use crate::replay::buffer_memory_bytes;

impl Pipeline {
    pub(super) fn emit_due(&mut self, now: Hns, events: &Sender<EngineEvent>) {
        if now >= self.next_stats {
            self.next_stats = now + STATS_INTERVAL;
            self.recheck_game();
            events.try_send(self.stats()).ok();
            if let Some(recorder) = &self.recorder {
                events.try_send(recorder.stats()).ok();
            }
            if let Some(event) = self.performance() {
                events.try_send(event).ok();
            }
        }
        if let Some(interval) = self.level_interval
            && now >= self.next_levels
        {
            self.next_levels = now + interval;
            events.try_send(self.levels()).ok();
        }
    }

    pub(super) fn next_deadline(&self) -> Hns {
        let deadline = match self.level_interval {
            Some(_) => self.next_stats.min(self.next_levels),
            None => self.next_stats,
        };
        match &self.post_roll {
            Some(post_roll) => {
                deadline.min(post_roll.cut.until() + self.video.origin + POST_ROLL_GRACE)
            }
            None => deadline,
        }
    }

    pub(in crate::engine) fn set_performance(&mut self, enabled: bool) {
        if enabled == self.performance.is_some() {
            return;
        }
        self.performance = enabled.then(|| {
            let mut history = FrameHistory::default();
            history.push(self.capture.counters(), None);
            (ProcessUsage::default(), history)
        });
        if enabled {
            self.performance();
        }
    }

    fn performance(&mut self) -> Option<EngineEvent> {
        let counters = self.capture.counters();
        let (usage, history) = self.performance.as_mut()?;
        let cpu_percent = usage.cpu_percent();
        history.push(counters, cpu_percent);
        let buffer_bytes: u64 = self.rings.iter().map(|ring| ring.bytes() as u64).sum();
        Some(EngineEvent::PerformanceStats {
            cpu_percent,
            cpu_max_percent: Some(history.cpu_max()),
            engine_bytes: paths::private_working_set()
                .map(|private| private.saturating_sub(buffer_memory_bytes(buffer_bytes))),
            buffer_bytes,
            buffered_secs: self.rings[0].buffered().as_secs_f64(),
            capture: Some(CapturePerformance {
                encoder: self.encoder.clone(),
                width: self.video.size.width,
                height: self.video.size.height,
                fps: self.video.fps,
                repeated_percent: history.repeated_percent(),
                late_total: history.late_total(),
                late_last_minute: history.late_last_minute(),
                lag_max_ms: history.lag_max_ms(),
            }),
        })
    }

    pub(in crate::engine) fn set_level_interval(&mut self, interval: Option<Hns>) {
        if self.level_interval.is_none() {
            self.next_levels = Hns::now();
        }
        self.level_interval = interval;
    }

    fn levels(&self) -> EngineEvent {
        EngineEvent::AudioLevels {
            levels: self.meters.iter().map(PeakMeter::take).collect(),
        }
    }

    fn stats(&self) -> EngineEvent {
        EngineEvent::ReplayStats {
            buffered_secs: self.rings[0].buffered().as_secs_f64(),
            bytes: self.rings.iter().map(|ring| ring.bytes() as u64).sum(),
        }
    }
}

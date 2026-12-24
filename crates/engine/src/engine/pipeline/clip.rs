use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use crossbeam_channel::Sender;

use super::Pipeline;
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::config::EngineConfig;
use crate::encode::write_thumbnail;
use crate::engine::AAC_PACKET;
use crate::engine::tracks::titled;
use crate::error::{EngineError, Result};
use crate::events::{EngineEvent, Localized, SaveOrigin, Severity, tell};
use crate::library::ensure_free_space;
use crate::mux::{Mp4Writer, MuxStream};
use crate::paths;
use crate::replay::{
    ClipPlan, PacketReader, ReplayPacket, TimedPacket, forget_saved, plan_clip, share_packet,
};

impl Pipeline {
    pub(in crate::engine) fn save(
        &mut self,
        requested: Hns,
        game: &str,
        config: &EngineConfig,
        events: &Sender<EngineEvent>,
    ) -> Result<()> {
        let root = config.storage.clips_root()?;
        let buffered: u64 = self.rings.iter().map(|ring| ring.bytes() as u64).sum();
        ensure_free_space(&root, buffered)?;
        let path = paths::replay_clip_path(&root, game, &paths::local_timestamp());
        let job = self.clip_job(requested, path, config)?;
        let events = events.clone();
        let save = std::thread::Builder::new()
            .name("palaclips-replay-save".into())
            .spawn(move || {
                let path = job.path.clone();
                let written = catch_unwind(AssertUnwindSafe(|| job.write()));
                let panicked = |_| Err(EngineError::Mux("unexpected end of the writing".into()));
                let event = match written.unwrap_or_else(panicked) {
                    Ok(event) => event,
                    Err(error) => {
                        tracing::warn!(%error, path = %path.display(), "écriture du clip impossible");
                        std::fs::remove_file(&path).ok();
                        EngineEvent::Alert {
                            severity: Severity::Warning,
                            text: Localized::new("clip_save_failed")
                                .with("reason", error.localized()),
                            message: format!("Clip non sauvegardé : {error}."),
                        }
                    }
                };
                tell(&events, event);
            })?;
        self.writers.keep(save);
        Ok(())
    }

    pub(in crate::engine) fn clip_job(
        &mut self,
        requested: Hns,
        path: PathBuf,
        config: &EngineConfig,
    ) -> Result<SaveJob> {
        if let Some(spool) = self.spool.as_mut() {
            spool.flush()?;
        }
        let duration = Hns(i64::from(config.replay.duration_secs) * HNS_PER_SECOND);
        let frame = Hns(HNS_PER_SECOND / i64::from(self.video.fps));
        let (video, audio) = self.rings.split_first().ok_or(EngineError::NoStream)?;
        let plan = plan_clip(video, audio, duration, frame, AAC_PACKET)
            .filter(ClipPlan::worth_saving)
            .ok_or(EngineError::ClipTooShort)?;
        let mut packets = Vec::new();
        for (stream, ring) in self.rings.iter().enumerate() {
            let from = if stream == 0 {
                plan.video_from
            } else {
                plan.audio_from[stream - 1]
            };
            for packet in ring.iter_from(from).take_while(|p| p.pts() < plan.end) {
                packets.push((packet.pts(), stream, packet.share()?));
            }
        }
        packets.sort_by_key(|(pts, stream, _)| (*pts, *stream));
        if let Some((video, audio)) = self.rings.split_first_mut() {
            forget_saved(video, audio, plan.end);
        }
        let shifts: Vec<i64> = self
            .time_bases
            .iter()
            .map(|base| {
                plan.start
                    .to_timebase(i64::from(base.num), i64::from(base.den))
            })
            .collect();
        Ok(SaveJob {
            path,
            specs: titled(&self.specs, config),
            shifts,
            packets,
            duration: plan.end - plan.start,
            requested,
        })
    }
}

pub(in crate::engine) struct SaveJob {
    path: PathBuf,
    specs: Vec<MuxStream>,
    shifts: Vec<i64>,
    packets: Vec<(Hns, usize, ReplayPacket)>,
    duration: Hns,
    requested: Hns,
}

impl SaveJob {
    pub(in crate::engine) fn write(self) -> Result<EngineEvent> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut writer = Mp4Writer::create(&self.path, &self.specs)?;
        let mut reader = PacketReader::default();
        let mut last_keyframe = None;
        for (_, stream, packet) in self.packets {
            let keyframe = stream == 0 && packet.is_keyframe();
            let mut packet = reader.read(packet)?;
            if keyframe {
                last_keyframe = Some(share_packet(&packet)?);
            }
            let shift = self.shifts[stream];
            packet.set_pts(packet.pts - shift);
            packet.set_dts(packet.dts - shift);
            writer.write(stream, packet)?;
        }
        writer.finish()?;
        let latency = Hns::now() - self.requested;
        let thumbnail = last_keyframe.and_then(|keyframe| {
            let path = paths::thumbnail_path(&self.path).ok()?;
            match write_thumbnail(&self.specs[0].codec_parameters, &keyframe, &path) {
                Ok(()) => Some(path.to_string_lossy().into_owned()),
                Err(error) => {
                    tracing::warn!(%error, "miniature du clip impossible");
                    None
                }
            }
        });
        tracing::info!(
            path = %self.path.display(),
            duration_s = self.duration.as_secs_f64(),
            latency_ms = latency.0 / 10_000,
            "clip sauvegardé"
        );
        Ok(EngineEvent::ClipSaved {
            path: self.path.to_string_lossy().into_owned(),
            duration_secs: self.duration.as_secs_f64(),
            save_latency_ms: (latency.0 / 10_000) as u64,
            thumbnail,
            origin: SaveOrigin::Replay,
        })
    }
}

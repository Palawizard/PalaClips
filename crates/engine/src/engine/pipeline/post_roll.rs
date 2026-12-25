use crossbeam_channel::Sender;

use super::{PendingRecord, Pipeline, PostRoll};
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::config::{EngineConfig, RecordSplit};
use crate::error::{EngineError, Result};
use crate::events::EngineEvent;
use crate::library::ensure_free_space;
use crate::record::{RecordKind, RecordTarget};
use crate::replay::{PostRollCut, forget_saved};

pub(super) const POST_ROLL_GRACE: Hns = Hns::from_millis(3_000);

impl Pipeline {
    pub(in crate::engine) fn start_post_roll(
        &mut self,
        until: Hns,
        game: &str,
        config: &EngineConfig,
        events: &Sender<EngineEvent>,
    ) -> Result<()> {
        let root = config.storage.clips_root()?;
        let buffered: u64 = self.rings.iter().map(|ring| ring.bytes() as u64).sum();
        ensure_free_space(&root, buffered)?;
        let before = Hns(i64::from(config.replay.duration_secs) * HNS_PER_SECOND);
        let video_from = self
            .recording_start(Some(before))
            .or_else(|| self.recording_start(None))
            .ok_or(EngineError::ClipTooShort)?;
        let pending = PendingRecord {
            target: RecordTarget {
                root,
                game: game.to_owned(),
                split: RecordSplit::Never,
                kind: RecordKind::Replay,
            },
            layout: self.record_layout(config),
            events: events.clone(),
        };
        let recorder = self.spawn_recorder(pending, video_from)?;
        let newest = self
            .rings
            .iter()
            .map(|ring| ring.newest().unwrap_or(Hns::ZERO))
            .collect();
        tracing::info!(
            after_s = (until - Hns::now()).as_secs_f64(),
            "clip running: live images are added until the end of the duration after the press"
        );
        self.post_roll = Some(PostRoll {
            recorder,
            cut: PostRollCut::new(until - self.video.origin, newest),
        });
        Ok(())
    }

    pub(in crate::engine) fn post_roll_running(&self) -> bool {
        self.post_roll.is_some()
    }

    // A clip whose file already failed has said why by itself.
    pub(in crate::engine) fn cuts_a_clip(&self) -> bool {
        self.post_roll
            .as_ref()
            .is_some_and(|post_roll| !post_roll.cut.done() && post_roll.recorder.is_running())
    }

    pub(in crate::engine) fn extend_post_roll(&mut self, until: Hns) -> Option<Hns> {
        let post_roll = self.post_roll.as_mut()?;
        post_roll.cut.extend_to(until - self.video.origin);
        Some(post_roll.cut.until() + self.video.origin)
    }

    pub(in crate::engine) fn finish_post_roll_at(&mut self, at: Hns) {
        if let Some(post_roll) = self.post_roll.as_mut() {
            post_roll.cut.finish_at(at - self.video.origin);
        }
    }

    pub(super) fn post_roll_over(&self, now: Hns) -> bool {
        self.post_roll.as_ref().is_some_and(|post_roll| {
            post_roll.cut.done()
                || now > post_roll.cut.until() + self.video.origin + POST_ROLL_GRACE
                || !post_roll.recorder.is_running()
        })
    }

    pub(super) fn end_post_roll(&mut self) {
        let Some(post_roll) = self.post_roll.take() else {
            return;
        };
        let end = post_roll.cut.until();
        let stopped = std::thread::Builder::new()
            .name("palaclips-post-roll-stop".into())
            .spawn(move || post_roll.recorder.stop());
        match stopped {
            Ok(writer) => self.writers.keep(writer),
            Err(error) => tracing::warn!(%error, "end of the running clip on the engine thread"),
        }
        if let Some((video, audio)) = self.rings.split_first_mut() {
            forget_saved(video, audio, end);
        }
        tracing::info!("running clip ended");
    }
}

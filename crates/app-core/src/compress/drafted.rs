use std::path::Path;
use std::sync::Arc;

use palaclips_engine::events::Localized;

use super::{Asked, CompressInput, CompressJob, ProbeView};
use crate::AppCore;
use crate::view::drafts::{CompressOptions, DraftMix, DraftRequest, StartJob, stored_mix};
use crate::view::mix::CompressMix;

pub type Probed = (ProbeView, Option<CompressMix>);

impl AppCore {
    pub fn compress_draft(&self, path: &str, mix: DraftMix) -> Result<Probed, Localized> {
        let probe = self.compress_probe(path)?;
        let mix = match mix {
            DraftMix::Chosen(mix) => mix,
            DraftMix::Stored => {
                // Any video can be compressed, but the tracks muted in a clip must not come back.
                let own = self
                    .clips_root()
                    .is_ok_and(|root| Path::new(path).starts_with(root));
                let stored = match self.clip_mix(path) {
                    Err(error) if own && error.code != "clip_unknown" => return Err(error),
                    mix => mix.unwrap_or_default(),
                };
                let titles = &probe.source.audio_tracks;
                let opening = self.player().opening();
                stored_mix(stored, titles, Some(&self.config().audio), opening)
            }
        };
        Ok((probe, mix))
    }

    // Straight to the queue, with the mix that the compression page would have found.
    pub fn compress_ask(
        self: &Arc<Self>,
        request: DraftRequest,
        options: &CompressOptions,
        asked: Option<Asked>,
    ) -> Result<Vec<CompressJob>, Localized> {
        let mix = match request.mix {
            DraftMix::Chosen(mix) => mix,
            DraftMix::Stored => self.compress_draft(&request.path, request.mix)?.1,
        };
        let (start, end) = (request.start_secs, request.end_secs);
        self.compress_start(vec![StartJob {
            key: 0,
            source: options.plan_input(&request.path, mix.as_ref(), start, end),
            plan: None,
            asked,
        }])
    }

    // Silent for a copy that was replaced meanwhile. The window may be closed when it ends.
    pub fn compress_for_discord(
        self: &Arc<Self>,
        path: &str,
        asked: Option<Asked>,
    ) -> Result<(), Localized> {
        let options = CompressOptions::for_discord(self.discord_plan());
        match self.compress_ask(DraftRequest::whole(path.to_owned()), &options, asked) {
            Ok(jobs) => {
                for job in &jobs {
                    let given_up = self.discord_copy().has_given_up(job);
                    if given_up {
                        self.compress_cancel(job.id);
                    }
                }
                Ok(())
            }
            Err(error) if self.discord_copy().refused(asked) => Err(error),
            Err(error) => {
                tracing::info!(code = error.code, path, "replaced copy refused");
                Ok(())
            }
        }
    }

    pub fn compress_start(
        self: &Arc<Self>,
        jobs: Vec<StartJob>,
    ) -> Result<Vec<CompressJob>, Localized> {
        let inputs = jobs.into_iter().map(|job| {
            let plan = match job.plan {
                Some(plan) => plan,
                None => self.compress_plan(&job.source)?.plan,
            };
            Ok(CompressInput {
                source: job.source,
                plan,
                asked: job.asked,
            })
        });
        self.compress_add(inputs.collect::<Result<_, Localized>>()?)
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::library::AudioSelection;

    use super::*;
    use crate::clips::{ClipMix, TrackMix};
    use crate::compress::JobState;
    use crate::testing::TestApp;
    use crate::view::discord::DiscordCopy;

    #[test]
    fn a_clip_whose_muted_tracks_cannot_be_read_is_refused() {
        let app = TestApp::new("draft-mix-unread");
        let clip = app.video_clip("ace");
        let draft = |path: &Path, mix| {
            let answer = app.core.compress_draft(&path.to_string_lossy(), mix);
            answer.map(drop).map_err(|error| error.code)
        };
        assert_eq!(draft(&clip, DraftMix::Stored), Err("library_loading"));
        assert_eq!(draft(&clip, DraftMix::Chosen(None)), Ok(()));
        let elsewhere = app.dir.join("elsewhere.mp4");
        std::fs::copy(&clip, &elsewhere).expect("copy");
        assert_eq!(draft(&elsewhere, DraftMix::Stored), Ok(()));
        app.open_library();
        assert_eq!(draft(&clip, DraftMix::Stored), Ok(()));
    }

    #[test]
    fn a_copy_given_up_before_it_was_queued_does_not_run() {
        let app = TestApp::new("draft-discord-given-up");
        app.core.compress.lock().expect("queue").worker = true;
        let clip = app.video_clip("ace").to_string_lossy().into_owned();
        let other = app.video_clip("win").to_string_lossy().into_owned();
        app.open_library();
        let start = |path: &str| {
            let started = app.core.discord_copy().start(path);
            started.expect("started").asked
        };
        let (replaced, cancelled) = (start(&clip), start(&other));
        app.core.discord_copy().cancel();
        let kept = start(&clip);
        for (path, asked) in [(&clip, replaced), (&other, cancelled), (&clip, kept)] {
            assert_eq!(app.core.compress_for_discord(path, asked), Ok(()));
        }
        let jobs = app.core.compress_jobs().into_iter();
        let stopped: Vec<_> = jobs
            .map(|job| matches!(job.state, JobState::Cancelled))
            .collect();
        assert_eq!(stopped, [true, true, false]);
    }

    #[test]
    fn a_copy_refused_with_the_window_closed_does_not_stay_on_its_way() {
        let app = TestApp::new("draft-discord-refused");
        app.open_library();
        let gone = app.dir.join("gone.mp4").to_string_lossy().into_owned();
        let start = || {
            let started = app.core.discord_copy().start(&gone);
            started.expect("started").asked
        };
        let asked = start();
        assert!(app.core.compress_for_discord(&gone, asked).is_err());
        assert!(!app.core.discord_copy().running());
        let replaced = start();
        app.core.discord_copy().start("win.mp4");
        assert_eq!(app.core.compress_for_discord(&gone, replaced), Ok(()));
        assert!(app.core.discord_copy().running());
    }

    #[test]
    fn a_copy_for_discord_has_the_sound_chosen_in_the_player() {
        let app = TestApp::new("draft-discord-mix");
        app.core.compress.lock().expect("queue").worker = true;
        let clip = app.video_clip_with_sound("ace");
        app.open_library();
        let path = clip.to_string_lossy().into_owned();
        let copied = || {
            *app.core.discord_copy() = DiscordCopy::default();
            let started = app.core.discord_copy().start(&path).expect("started");
            let queued = app.core.compress_for_discord(&path, started.asked);
            assert_eq!(queued, Ok(()));
            let id = app.core.compress_jobs().pop().expect("job").id;
            app.core.compress.lock().expect("queue").requests[&id].clone()
        };
        let whole = copied();
        assert_eq!(whole.source.audio, None);
        assert!(whole.plan.copy_bytes.is_some());
        let quieter = TrackMix {
            volume: 0.5,
            mute: false,
            solo: false,
        };
        let mix = ClipMix {
            tracks: vec![quieter],
            full_mix_chosen: true,
        };
        app.core.set_clip_mix(&path, mix).expect("mix");
        let mixed = copied();
        let chosen = AudioSelection {
            tracks: vec![0],
            gains: vec![0.5],
        };
        assert_eq!(mixed.source.audio, Some(chosen));
        assert_eq!(mixed.plan.copy_bytes, None, "no longer the clip as it is");
    }

    #[test]
    fn a_compression_asked_for_directly_keeps_the_part_and_the_sound() {
        let app = TestApp::new("draft-ask");
        app.core.compress.lock().expect("queue").worker = true;
        let clip = app.video_clip("ace");
        app.open_library();
        let path = clip.to_string_lossy().into_owned();
        let ask = |mix| {
            let request = DraftRequest {
                path: path.clone(),
                start_secs: 0.2,
                end_secs: Some(0.6),
                mix,
            };
            let options = CompressOptions::default();
            app.core.compress_ask(request, &options, None)
        };
        let sound = |level: f32| AudioSelection {
            tracks: vec![0],
            gains: vec![level],
        };
        let chosen = CompressMix {
            single: sound(0.5),
            all: sound(1.0),
        };
        ask(DraftMix::Chosen(Some(chosen))).expect("asked");
        let source = app.core.next_request().expect("queued").1.source;
        assert_eq!((source.start_secs, source.end_secs), (0.2, Some(0.6)));
        assert_eq!(source.audio, Some(sound(0.5)));

        app.stop_watching();
        app.break_library();
        let unread = ask(DraftMix::Stored).expect_err("the muted tracks are not known");
        assert_eq!(unread.code, "library_failed");
    }
}

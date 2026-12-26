use std::path::PathBuf;
use std::sync::Arc;

use palaclips_engine::events::Localized;
use palaclips_engine::library::{JoinRequest, check_join, join_clips};

use crate::AppCore;
use crate::actions::about_clips;
use crate::export::{CANCELLED, Reserved, by_steps};
use crate::i18n::text;
use crate::rendering::guarded;
use crate::shell::AppEvent;

#[derive(Debug, Clone)]
pub struct JoinProgress {
    pub id: u32,
    pub progress: f64,
}

#[derive(Debug, Clone)]
pub struct JoinFinished {
    pub id: u32,
    pub sources: Vec<String>,
    pub path: Option<String>,
    pub error: Option<Localized>,
}

impl JoinFinished {
    // Someone who cancelled knows why there is no file.
    pub fn failure(&self) -> Option<&Localized> {
        let error = self.error.as_ref();
        error.filter(|error| error.code != CANCELLED)
    }

    // What someone has to read when the box is not there to show it.
    pub fn trouble(&self) -> Option<Localized> {
        self.failure()
            .map(|error| about_clips(&self.sources, error))
    }
}

impl AppCore {
    pub(crate) fn known_clips(&self, paths: &[String]) -> Result<Vec<PathBuf>, Localized> {
        let known = paths.iter().map(|path| {
            let known = self.known_clip(path);
            known.map_err(|error| about_clips(std::slice::from_ref(path), &error))
        });
        known.collect()
    }

    pub fn can_join(&self, paths: &[String]) -> Result<(), Localized> {
        check_join(&self.known_clips(paths)?).map_err(|error| error.localized())
    }

    // Known before the start: an event may come before the answer.
    pub fn next_join(&self) -> u32 {
        self.next_video()
    }

    // In the order given, in a new file beside the first clip.
    pub fn start_join(self: &Arc<Self>, id: u32, paths: Vec<String>) -> Result<(), Localized> {
        let sources = self.known_clips(&paths)?;
        let first = sources
            .first()
            .ok_or_else(|| Localized::new("clip_unknown"))?;
        let stem = first.file_stem().unwrap_or_default().to_string_lossy();
        let suffix = text(self.language(), "join.suffix");
        let wanted = first.with_file_name(format!("{stem}_{suffix}.mp4"));
        let Reserved { cancel, output } = self.reserve(id, &wanted, false)?;
        self.keep_from_the_quota(sources.iter());
        let request = JoinRequest { sources, output };
        self.write_apart(id, move |core| {
            let mut report = by_steps(|progress| {
                let moved = JoinProgress { id, progress };
                core.shell.emit(&AppEvent::JoinProgress(moved));
            });
            let written = guarded(&request.sources[0], &request.output, || {
                join_clips(&request, &mut report, &cancel)
            });
            core.forget_export(id);
            let output = request.output.to_string_lossy().into_owned();
            if written.is_ok() {
                // With its clips kept, it could be the only one left to delete.
                core.keep_from_the_quota(std::iter::once(&request.output));
                core.library_changed(&[request.output]);
            }
            core.shell.emit(&AppEvent::JoinFinished(JoinFinished {
                id,
                sources: paths,
                path: written.is_ok().then_some(output),
                error: written.err(),
            }));
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::testing::TestApp;

    fn named(clips: &[&Path]) -> Vec<String> {
        let clips = clips.iter();
        clips
            .map(|clip| clip.to_string_lossy().into_owned())
            .collect()
    }

    fn finished(app: &TestApp) -> JoinFinished {
        let ended = |event: &AppEvent| matches!(event, AppEvent::JoinFinished(_));
        app.shell.wait_for(ended);
        let events = app.shell.events().into_iter();
        let mut ended = events.filter_map(|event| match event {
            AppEvent::JoinFinished(finished) => Some(finished),
            _ => None,
        });
        ended.next().expect("finished")
    }

    #[test]
    fn joined_clips_are_a_new_clip_beside_the_first_one() {
        let app = TestApp::new("join-done");
        let [first, second] = ["premier", "second"].map(|name| app.video_clip_with_sound(name));
        app.core.open_library().expect("library");
        let clips = named(&[&first, &second]);
        app.core.can_join(&clips).expect("alike");
        let id = app.core.next_join();
        app.core.start_join(id, clips).expect("started");
        let finished = finished(&app);
        assert_eq!((finished.id, finished.error), (id, None));
        let joined = first.with_file_name("premier_assemblage.mp4");
        assert_eq!(finished.path.as_deref(), joined.to_str());
        let length = |path: &Path| {
            let clip = app.core.get_clip(&path.to_string_lossy()).expect("clip");
            clip.duration_secs
        };
        let whole = length(&first) + length(&second);
        assert!((length(&joined) - whole).abs() < 0.1, "{whole}");
        assert!(app.core.exports.lock().expect("exports").is_empty());
    }

    #[test]
    fn clips_that_are_not_alike_are_refused_with_the_reason_and_no_file() {
        let app = TestApp::new("join-refused");
        let (silent, heard) = (app.video_clip("muet"), app.video_clip_with_sound("son"));
        app.core.open_library().expect("library");
        let clips = named(&[&silent, &heard]);
        let refused = app.core.can_join(&clips).expect_err("not alike");
        app.core.start_join(7, clips).expect("started");
        let finished = finished(&app);
        assert_eq!(finished.error.as_ref(), Some(&refused));
        assert!(finished.path.is_none());
        assert!(!silent.with_file_name("muet_assemblage.mp4").exists());
        let told = finished.trouble().expect("told");
        assert_eq!(told.params["clip"], "muet.mp4");
        assert_eq!(told.params["reason"]["code"], refused.code);
    }

    #[test]
    fn a_join_stopped_on_its_way_leaves_no_file_and_no_failure() {
        let app = TestApp::new("join-stopped");
        let [first, second] = ["premier", "second"].map(|name| app.video_clip_with_sound(name));
        app.core.open_library().expect("library");
        let held = app.shell.hold_a_join();
        let clips = named(&[&first, &second]);
        app.core.start_join(7, clips).expect("started");
        app.shell
            .wait_for(|event| matches!(event, AppEvent::JoinProgress(_)));
        app.core.cancel_export(7);
        held.send(()).expect("held");
        let finished = finished(&app);
        assert_eq!(
            finished.error.as_ref().map(|error| error.code),
            Some(CANCELLED)
        );
        assert!(finished.path.is_none() && finished.trouble().is_none());
        let folder = first.parent().expect("folder");
        let files = std::fs::read_dir(folder).expect("folder");
        let names = files.map(|file| file.expect("file").file_name().into_string().expect("name"));
        let left: Vec<String> = names.filter(|name| name.contains("assemblage")).collect();
        assert_eq!(left, Vec::<String>::new());
        assert!(app.core.exports.lock().expect("exports").is_empty());
    }

    #[test]
    fn the_quota_takes_neither_the_joined_clips_nor_their_video() {
        let app = TestApp::with_engine("join-quota");
        let clips = ["premier", "second"].map(|name| app.video_clip(name));
        let size = |path: &Path| std::fs::metadata(path).expect("clip").len();
        let left = 1_000_000_000 - clips.iter().map(|clip| size(clip)).sum::<u64>();
        let filler = app.large_clip("filler", left);
        app.core.open_library().expect("library");
        app.stop_watching();
        let filler = named(&[&filler]);
        assert!(app.core.set_clips_favorite(filler, true).1.is_empty());
        app.core.quota_preview(1).expect("preview");
        let quota = serde_json::json!({ "storage": { "quota_gb": 1 } });
        app.core.set_config(quota).expect("quota");

        let held = app.shell.hold_a_join();
        let asked = named(&[&clips[0], &clips[1]]);
        app.core.start_join(7, asked).expect("started");
        app.shell
            .wait_for(|event| matches!(event, AppEvent::JoinProgress(_)));
        let saved = app.video_clip("saved-meanwhile");
        app.core.library_changed(std::slice::from_ref(&saved));
        assert!(!saved.exists(), "the quota is over");
        assert!(clips.iter().all(|clip| clip.exists()), "still being read");

        held.send(()).expect("held");
        let joined = finished(&app).path.expect("joined");
        assert!(Path::new(&joined).exists());
        assert!(clips.iter().all(|clip| clip.exists()));
    }

    #[test]
    fn the_clip_that_stops_a_join_is_the_one_that_is_named() {
        let app = TestApp::new("join-damaged");
        let [first, second] = ["premier", "second"].map(|name| app.video_clip_with_sound(name));
        app.core.open_library().expect("library");
        std::fs::write(&second, b"not a video any more").expect("damaged");
        app.core
            .start_join(7, named(&[&first, &second]))
            .expect("started");
        let told = finished(&app).trouble().expect("told");
        assert_eq!(told.code, "clip_failed");
        assert_eq!(
            told.params["clip"],
            second
                .file_name()
                .and_then(|name| name.to_str())
                .expect("name")
        );
    }

    #[test]
    fn only_clips_of_the_library_can_be_joined() {
        let app = TestApp::new("join-stranger");
        let clip = app.video_clip("clip");
        app.core.open_library().expect("library");
        let stranger = app.dir.join("stranger.mp4");
        std::fs::copy(&clip, &stranger).expect("copy");
        let clips = named(&[&clip, &stranger]);
        let refused = [
            app.core.can_join(&clips).expect_err("stranger"),
            app.core.start_join(7, clips).expect_err("stranger"),
            app.core.start_join(8, Vec::new()).expect_err("nothing"),
        ];
        for error in &refused[..2] {
            assert_eq!(error.code, "clip_failed");
            assert_eq!(error.params["clip"], "stranger.mp4");
            assert_eq!(error.params["reason"]["code"], "clip_unknown");
        }
        assert_eq!(refused[2].code, "clip_unknown");
        assert!(app.core.exports.lock().expect("exports").is_empty());
    }

    #[test]
    fn a_cancelled_join_is_not_a_failure() {
        let ended = JoinFinished {
            id: 1,
            sources: vec!["a.mp4".into(), "b.mp4".into()],
            path: None,
            error: Some(Localized::new(CANCELLED)),
        };
        assert!(ended.trouble().is_none());
        let full = JoinFinished {
            error: Some(Localized::new("disk_full")),
            ..ended
        };
        assert_eq!(full.trouble().expect("told").params["others"], 1);
    }
}

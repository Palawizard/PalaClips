use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::compress::{CompressInput, CompressJob, PlanView, ProbeView, is_video};
use palaclips_app_core::view::alerts::NOTICE;
use palaclips_app_core::view::compress::{height_choices, rate_choices};
use palaclips_app_core::view::drafts::{
    DraftMix, DraftRequest, PlanJob, ProbeJob, StartJob, stored_mix,
};
use palaclips_app_core::view::mix::CompressMix;
use palaclips_engine::events::Localized;
use palaclips_engine::library::{CompressPlan, SourceInfo};
use slint::Global;

use super::CompressPage;
use crate::ui::Compress;
use crate::wiring::{after, handler, on};
use crate::worker::noted;
use crate::{dialogs, window};

type Probed = (ProbeView, Option<CompressMix>);

impl CompressPage {
    pub fn add(&self, requests: Vec<DraftRequest>) {
        if requests.is_empty() {
            return;
        }
        let jobs = self.state.borrow_mut().drafts.add(requests);
        jobs.into_iter().for_each(|job| self.probe(job));
        self.draw();
    }

    pub fn add_files(&self, paths: impl IntoIterator<Item = String>) {
        self.add(paths.into_iter().map(DraftRequest::whole).collect());
    }

    pub fn files_over(&self, over: bool) {
        Compress::get(&self.ui).set_dropping(over && self.shown.get());
    }

    pub fn dropped(&self, path: &Path) {
        self.files_over(false);
        if !self.shown.get() {
            return;
        }
        if is_video(path) {
            self.add_files([path.to_string_lossy().into_owned()]);
        } else {
            let name = path.file_name().unwrap_or(path.as_os_str());
            let refused = Localized::new("compress_not_a_video");
            self.tell(refused.with("name", name.to_string_lossy()));
        }
    }

    pub(super) fn pick_files(&self) {
        let picked = |files: Vec<PathBuf>| {
            let files = files.iter().map(|file| file.to_string_lossy().into_owned());
            window::with_page(|page| page.compress().add_files(files));
        };
        let asked = dialogs::pick_videos(
            slint::ComponentHandle::window(&self.ui),
            self.core.language(),
            picked,
        );
        if let Err(error) = asked {
            self.tell(error);
        }
    }

    fn probe(&self, job: ProbeJob) {
        let ProbeJob { key, path, mix } = job;
        self.files.run(
            move |core| noted(probed(core, &path, mix), &path),
            move |answer| window::with_page(|page| page.compress().probe_answered(key, answer)),
        );
    }

    fn probe_answered(&self, key: u32, answer: Result<Probed, Localized>) {
        let job = self.state.borrow_mut().drafts.probed(key, answer);
        if let Some(job) = job {
            self.plan(job);
        }
        self.draw();
    }

    pub(super) fn plan(&self, job: PlanJob) {
        let PlanJob { ticket, input } = job;
        self.files.run(
            move |core| noted(core.compress_plan(&input), &input.path),
            move |answer: Result<PlanView, Localized>| {
                window::with_page(|page| {
                    let page = page.compress();
                    page.state.borrow_mut().drafts.planned(ticket, answer);
                    page.draw();
                });
            },
        );
    }

    fn edit(&self, key: i32, edit: impl FnOnce(&SourceInfo, &mut CompressPlan)) {
        let mut state = self.state.borrow_mut();
        state.drafts.edit_plan(key as u32, edit);
        drop(state);
        self.draw();
    }

    fn remove_draft(&self, key: i32) {
        self.state.borrow_mut().drafts.remove(&[key as u32]);
        self.draw();
        self.focus_the_queue();
    }

    // What was under the focus is gone.
    fn focus_the_queue(&self) {
        let shown = Compress::get(&self.ui);
        if self.models.drafts.len() + self.models.jobs.len() == 0 {
            shown.set_pick_requests(shown.get_pick_requests().wrapping_add(1));
        } else {
            shown.set_queue_requests(shown.get_queue_requests().wrapping_add(1));
        }
    }

    fn forget_messages(&self) {
        self.notice.stop();
        let mut state = self.state.borrow_mut();
        (state.error, state.copied) = (None, false);
    }

    fn start(&self) {
        let jobs = self.state.borrow().drafts.start();
        if jobs.is_empty() || self.state.borrow().starting {
            return;
        }
        self.forget_messages();
        self.state.borrow_mut().starting = true;
        self.draw();
        let keys: Vec<u32> = jobs.iter().map(|job| job.key).collect();
        let paths = jobs.iter().map(|job| job.source.path.clone()).collect();
        let core = self.core.clone();
        self.files.act(
            paths,
            move |_| noted(start(&core, jobs), "file de compression"),
            move |page, answer| page.compress().started(&keys, answer),
        );
    }

    fn started(&self, keys: &[u32], answer: Result<Vec<CompressJob>, Localized>) {
        self.state.borrow_mut().starting = false;
        match answer {
            Ok(_) => {
                self.state.borrow_mut().drafts.remove(keys);
                self.draw();
                self.focus_the_queue();
            }
            Err(error) => {
                self.draw();
                window::tell(vec![error]);
            }
        }
    }

    // The page may be another one by the time a failure comes.
    fn act(
        &self,
        work: impl FnOnce(&AppCore) -> Result<(), Localized> + Send + 'static,
        done: fn(&Rc<Self>),
    ) {
        self.forget_messages();
        self.draw();
        self.worker.act(
            Vec::new(),
            move |core| noted(work(core), "file de compression"),
            move |page, answer| match answer {
                Ok(()) => done(page.compress()),
                Err(error) => window::tell(vec![error]),
            },
        );
    }

    fn copied(self: &Rc<Self>) {
        if self.shown.get() {
            self.state.borrow_mut().copied = true;
            self.draw();
            after(&Rc::downgrade(self), &self.notice, NOTICE, |page| {
                page.state.borrow_mut().copied = false;
                page.draw();
            });
        }
    }

    pub(super) fn connect_queue(self: &Rc<Self>) {
        let shown = Compress::get(&self.ui);
        let page = Rc::downgrade(self);
        on!(shown, page, on_pick_height, |page, key, index| {
            let language = page.core.language();
            page.edit(key, |source, plan| {
                if let Some(height) = height_choices(language, source).get(index as usize) {
                    plan.height = height.value;
                    plan.width = source.width_at(height.value);
                }
            });
        });
        on!(shown, page, on_pick_rate, |page, key, index| {
            let language = page.core.language();
            page.edit(key, |source, plan| {
                if let Some(rate) = rate_choices(language, source).get(index as usize) {
                    plan.fps = rate.value;
                }
            });
        });
        on!(shown, page, on_pick_kbps, |page, key, kbps| {
            page.edit(key, |_, plan| plan.video_kbps = kbps as u32);
        });
        on!(shown, page, on_remove_draft, |page, key| page
            .remove_draft(key));
        shown.on_start(handler(self, |page| page.start()));
        on!(shown, page, on_cancel, |page, id| page
            .core
            .compress_cancel(id as u32));
        on!(shown, page, on_copy, |page, id| {
            page.act(move |core| core.compress_copy(id as u32), Self::copied);
        });
        on!(shown, page, on_show, |page, id| {
            page.act(move |core| core.compress_reveal(id as u32), |_| {});
        });
        on!(shown, page, on_retry, |page, id| {
            let core = page.core.clone();
            page.act(move |_| core.compress_retry(id as u32), |_| {});
        });
        on!(shown, page, on_remove_job, |page, id| {
            page.core.compress_remove(id as u32);
            page.draw();
            page.focus_the_queue();
        });
        shown.on_clear(handler(self, |page| {
            page.core.compress_clear();
            page.draw();
            page.focus_the_queue();
        }));
    }
}

fn probed(core: &AppCore, path: &str, mix: DraftMix) -> Result<Probed, Localized> {
    let probe = core.compress_probe(path)?;
    let mix = match mix {
        DraftMix::Chosen(mix) => mix,
        DraftMix::Stored => {
            // Any video can be compressed, but the tracks muted in a clip must not come back.
            let own = core
                .clips_root()
                .is_ok_and(|root| Path::new(path).starts_with(root));
            let stored = match core.clip_mix(path) {
                Err(error) if own && error.code != "clip_unknown" => return Err(error),
                mix => mix.unwrap_or_default(),
            };
            let titles = &probe.source.audio_tracks;
            let mute = core.player().mute_full_mix;
            stored_mix(stored, titles, Some(&core.config().audio), mute)
        }
    };
    Ok((probe, mix))
}

fn start(core: &Arc<AppCore>, jobs: Vec<StartJob>) -> Result<Vec<CompressJob>, Localized> {
    let inputs = jobs.into_iter().map(|job| {
        let plan = match job.plan {
            Some(plan) => plan,
            None => core.compress_plan(&job.source)?.plan,
        };
        Ok(CompressInput {
            source: job.source,
            plan,
        })
    });
    core.compress_add(inputs.collect::<Result<_, Localized>>()?)
}

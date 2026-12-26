use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::compress::CompressJob;
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::compress::{
    FREE_MB, VIDEO_KBPS, codec_choices, codec_help, destination, finished_text, preset_choices,
    start_label,
};
use palaclips_app_core::view::drafts::{CompressOptions, Drafts, Preset};
use palaclips_engine::events::Localized;
use palaclips_engine::library::CompressCodec;
use slint::{ComponentHandle, Global, Timer};

use crate::menus::Choices;
use crate::pictures::{Holder, Pictures, Thumbnail};
use crate::rows::Rows;
use crate::ui::{Compress, DraftRow, JobRow, MainWindow};
use crate::wiring::{handler, on};
use crate::worker::Worker;

mod picker;
mod queue;
mod scene;
#[cfg(test)]
mod tests;

use picker::PickerBox;

#[derive(Default)]
struct Models {
    presets: Choices<Preset>,
    codecs: Choices<CompressCodec>,
    drafts: Rows<DraftRow>,
    jobs: Rows<JobRow>,
}

#[derive(Default)]
struct State {
    drafts: Drafts,
    error: Option<Localized>,
    copied: bool,
    starting: bool,
}

pub struct CompressPage {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    // Reading long videos must not delay what someone asks in the meantime.
    files: Worker,
    picker: Rc<PickerBox>,
    shown: Cell<bool>,
    state: RefCell<State>,
    pictures: Rc<Pictures>,
    models: Models,
    notice: Timer,
}

impl CompressPage {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        files: Worker,
        pictures: &Rc<Pictures>,
    ) -> Rc<Self> {
        let page = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            files,
            picker: PickerBox::new(ui, core, worker, pictures),
            shown: Cell::new(false),
            state: RefCell::default(),
            pictures: pictures.clone(),
            models: Models::default(),
            notice: Timer::default(),
        });
        page.connect_models();
        page.connect_options();
        page.connect_queue();
        page
    }

    pub fn show(&self) {
        self.shown.set(true);
        self.draw();
    }

    // What is in the queue stays for the next time.
    pub fn hide(&self) {
        if self.shown.replace(false) {
            self.picker.close();
            self.notice.stop();
            self.state.borrow_mut().copied = false;
            self.pictures.leave(Holder::Queue);
            let shown = Compress::get(&self.ui);
            shown.set_dropping(false);
            shown.set_finished(String::new().into());
            self.models
                .drafts
                .update(Vec::new(), |_| (), scene::same_draft);
            self.models.jobs.replace(Vec::new());
        }
    }

    pub fn refresh(&self) {
        self.draw();
        self.picker.draw();
    }

    pub fn options(&self) -> CompressOptions {
        self.state.borrow().drafts.options().clone()
    }

    pub fn picker(&self) -> &Rc<PickerBox> {
        &self.picker
    }

    #[cfg(test)]
    pub fn files(&self) -> &Worker {
        &self.files
    }

    pub fn library_changed(&self, change: &LibraryChange) {
        let mut state = self.state.borrow_mut();
        state.drafts.mark_missing(&change.removed);
        let jobs = state.drafts.read_again();
        drop(state);
        jobs.into_iter().for_each(|job| self.probe(job));
        self.draw();
        self.picker.library_changed(change.clone());
    }

    pub fn clip_replaced(&self, path: &str) {
        self.state.borrow_mut().drafts.forget_replaced(path);
        self.draw();
    }

    // Gives back the trouble of a file nobody sees in the queue: someone else has to tell it.
    pub fn job_changed(&self, job: &CompressJob) -> Vec<Localized> {
        if !self.shown.get() {
            return job.trouble();
        }
        if let Some(finished) = finished_text(self.core.language(), job) {
            Compress::get(&self.ui).set_finished(finished.into());
        }
        self.draw();
        Vec::new()
    }

    pub fn tell(&self, error: Localized) {
        self.state.borrow_mut().error = Some(error);
        self.draw();
    }

    fn draw(&self) {
        if !self.shown.get() {
            return;
        }
        let language = self.core.language();
        let shown = Compress::get(&self.ui);
        let state = self.state.borrow();
        let options = state.drafts.options();
        let models = &self.models;
        models.presets.offer(preset_choices(language));
        models.codecs.offer(codec_choices(language));
        shown.set_preset(models.presets.place(&options.preset));
        shown.set_free(options.preset == Preset::Other);
        shown.set_free_mb(options.free_mb as i32);
        shown.set_codec(models.codecs.place(&options.codec));
        shown.set_codec_help(codec_help(language, options.codec).into());
        shown.set_all_tracks(options.all_tracks);
        let error = state.error.as_ref();
        shown.set_error(
            error
                .map(|error| message(language, error).into())
                .unwrap_or_default(),
        );
        shown.set_copied(state.copied);
        let ready = state.drafts.ready().count();
        shown.set_start_label(start_label(language, ready).into());
        let sources = state.drafts.ready().map(|draft| draft.path.as_str());
        shown.set_destination(destination(language, sources).into());
        shown.set_ready(ready > 0 && !state.starting);
        drop(state);
        self.draw_queue();
    }

    fn draw_queue(&self) {
        let language = self.core.language();
        let jobs = self.core.compress_jobs();
        let state = self.state.borrow();
        let drafts = state.drafts.all();
        let target_bytes = state.drafts.options().target_bytes();
        let thumbnail = |path: &str| {
            let file = state.drafts.thumbnail_of(path);
            Thumbnail::of_video(path, file.map(str::to_owned))
        };
        let paths = drafts.iter().map(|draft| draft.path.as_str());
        let paths = paths.chain(jobs.iter().map(|job| job.source.as_str()));
        let thumbnails: Vec<Thumbnail> = paths.map(thumbnail).collect();
        let (of_drafts, of_jobs) = thumbnails.split_at(drafts.len());
        self.pictures.show(Holder::Queue, &thumbnails);
        let pictures = &self.pictures;
        let rows = drafts.iter().zip(of_drafts).map(|(draft, thumbnail)| {
            let picture = pictures.of(thumbnail);
            scene::draft_row(language, draft, target_bytes, picture)
        });
        let draft_rows = rows.collect();
        let rows = jobs.iter().zip(of_jobs);
        let rows =
            rows.map(|(job, thumbnail)| scene::job_row(language, job, pictures.of(thumbnail)));
        // The jobs first: a queue that is never empty in between keeps its title, and the focus on it.
        self.models
            .jobs
            .update(rows.collect(), |row| row.id, JobRow::eq);
        self.models
            .drafts
            .update(draft_rows, |row| row.key, scene::same_draft);
        Compress::get(&self.ui).set_clearable(jobs.iter().any(CompressJob::is_finished));
    }

    pub fn pictures_read(&self) {
        self.picker.pictures_read();
        if self.shown.get() {
            self.draw_queue();
        }
    }

    fn change_options(&self, change: impl FnOnce(&mut CompressOptions)) {
        let jobs = {
            let drafts = &mut self.state.borrow_mut().drafts;
            let mut options = drafts.options().clone();
            change(&mut options);
            if options == *drafts.options() {
                return;
            }
            drafts.set_options(options)
        };
        jobs.into_iter().for_each(|job| self.plan(job));
        self.draw();
    }

    fn connect_models(&self) {
        let shown = Compress::get(&self.ui);
        shown.set_presets(self.models.presets.model());
        shown.set_codecs(self.models.codecs.model());
        shown.set_drafts(self.models.drafts.model());
        shown.set_jobs(self.models.jobs.model());
        shown.set_least_mb(*FREE_MB.start());
        shown.set_most_mb(*FREE_MB.end());
        shown.set_least_kbps(*VIDEO_KBPS.start());
        shown.set_most_kbps(*VIDEO_KBPS.end());
    }

    fn connect_options(self: &Rc<Self>) {
        let shown = Compress::get(&self.ui);
        let page = Rc::downgrade(self);
        on!(shown, page, on_pick_preset, |page, index| {
            if let Some(preset) = page.models.presets.at(index) {
                page.change_options(|options| options.preset = preset);
            }
        });
        on!(shown, page, on_pick_free, |page, megabytes| {
            page.change_options(|options| options.free_mb = megabytes as u32);
        });
        on!(shown, page, on_pick_codec, |page, index| {
            if let Some(codec) = page.models.codecs.at(index) {
                page.change_options(|options| options.codec = codec);
            }
        });
        on!(shown, page, on_keep_tracks, |page, kept| {
            page.change_options(|options| options.all_tracks = kept);
        });
        shown.on_pick_clips(handler(self, |page| page.picker.open()));
        shown.on_pick_files(handler(self, |page| page.pick_files()));
    }
}

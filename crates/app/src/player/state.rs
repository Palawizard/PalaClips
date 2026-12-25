use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use palaclips_app_core::AppCore;
use palaclips_app_core::clips::{ClipMix, TrackMix};
use palaclips_app_core::export::ExportInput;
use palaclips_app_core::i18n::Language;
use palaclips_app_core::settings;
use palaclips_app_core::view::cut::{
    AtCutEnd, Cut, CutEdge, Jump, frame_secs, image_at, nearest_image,
};
use palaclips_app_core::view::drafts::{DraftMix, DraftRequest};
use palaclips_app_core::view::export::Export;
use palaclips_app_core::view::extract::Extract;
use palaclips_app_core::view::format::{precise_time, typed_time};
use palaclips_app_core::view::mix::{change_track, compress_mix, heard_mix, opening_mix};
use palaclips_app_core::view::player::Troubles;
use palaclips_app_core::view::scrub::{ScrubMedia, ScrubSession};
use palaclips_app_core::view::tracks::kind_of_title;
use palaclips_app_core::view::zoom::Zoom;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::{Localized, TrackKind};
use palaclips_engine::library::Clip;
use slint::Image;

use super::media::Media;
use super::origin::Origin;
use super::surface::Surface;

// What a player of a closed page still says must not reach the clip opened since.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct ClipToPlay {
    pub clip: Clip,
    pub mix: Option<ClipMix>,
    pub plays: bool,
}

impl ClipToPlay {
    pub fn read(core: &AppCore, path: &str, plays: bool) -> Result<Self, Localized> {
        Ok(Self {
            clip: core.get_clip(path)?,
            mix: core.clip_mix(path)?,
            plays,
        })
    }
}

#[derive(Default)]
pub enum Wave {
    #[default]
    Waiting,
    Read {
        peaks: Vec<u8>,
        picture: Image,
    },
    // The clip was listed with a track that its file does not have.
    Missing,
}

#[derive(Debug, Clone, Copy)]
pub enum CopyOf {
    Clip,
    Export,
    Shared,
}

// An action that succeeds leaves the failure of another one on the page.
pub fn keep_error<T>(slot: &mut Option<Localized>, answer: Result<T, Localized>) -> Option<T> {
    answer.map_err(|error| *slot = Some(error)).ok()
}

pub struct Opened {
    pub id: u64,
    pub clip: Clip,
    pub kinds: Vec<TrackKind>,
    pub mix: ClipMix,
    pub mix_unsaved: bool,
    pub duration: f64,
    pub zoom: Zoom,
    pub cut: Cut,
    pub cut_held: bool,
    pub media: Media,
    pub surface: Option<Surface>,
    pub plays: bool,
    // Closed for a moment: the extract is taking the place of the file.
    pub released: bool,
    pub scrub: ScrubSession,
    before: f64,
    pub readable: Vec<bool>,
    pub late: Vec<usize>,
    pub damaged: Vec<usize>,
    pub troubles: Troubles,
    pub waves: Vec<Wave>,
    pub waves_error: Option<Localized>,
    pub failure: Option<Localized>,
    pub error: Option<Localized>,
    pub copied: bool,
    pub extract: Extract,
    pub export: Export,
    pub origin: Option<Box<Origin>>,
}

impl Opened {
    pub fn new(found: ClipToPlay, audio: &AudioSettings, language: Language) -> Self {
        let ClipToPlay { clip, mix, plays } = found;
        let kinds = clip.tracks.iter();
        let kinds: Vec<TrackKind> = kinds
            .map(|title| kind_of_title(title, Some(audio)))
            .collect();
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            mix: opening_mix(kinds.len(), mix),
            mix_unsaved: false,
            duration: clip.duration_secs,
            zoom: Zoom::whole(clip.duration_secs),
            cut: Cut::whole(clip.duration_secs),
            cut_held: false,
            media: Media::default(),
            surface: None,
            plays,
            released: false,
            scrub: ScrubSession::default(),
            before: 0.0,
            readable: Vec::new(),
            late: Vec::new(),
            damaged: Vec::new(),
            troubles: Troubles::default(),
            waves: kinds.iter().map(|_| Wave::Waiting).collect(),
            waves_error: None,
            failure: None,
            error: None,
            copied: false,
            extract: Extract::new(&clip.name, language),
            export: Export::default(),
            origin: None,
            kinds,
            clip,
        }
    }

    pub fn heard(&self, player: settings::Player) -> ClipMix {
        ClipMix {
            tracks: heard_mix(&self.kinds, &self.mix, player.mute_full_mix),
            full_mix_chosen: self.mix.full_mix_chosen,
        }
    }

    // The files keep a full mix that only the setting muted, so this reads the mix someone chose.
    pub fn export(&mut self, language: Language) -> Option<ExportInput> {
        if self.export.running || !self.extract.is_ready() {
            return None;
        }
        self.export = Export::started();
        let (path, cut) = (&self.clip.path, self.cut);
        Some(self.extract.request(path, cut, &self.mix, language))
    }

    // The part that is kept and the mix someone chose go with the clip.
    pub fn to_compress(&self, player: settings::Player) -> DraftRequest {
        let mix = compress_mix(&self.kinds, &self.mix, player.mute_full_mix);
        let part = (!self.cut.is_whole(self.duration)).then_some(self.cut);
        DraftRequest {
            path: self.clip.path.clone(),
            start_secs: part.map_or(0.0, |cut| cut.start),
            end_secs: part.map(|cut| cut.end),
            mix: DraftMix::Chosen(mix),
        }
    }

    // The next player says again what goes wrong, not what has come back.
    pub fn forget_failure(&mut self) {
        self.failure = None;
        self.troubles = Troubles::default();
        self.late.clear();
        self.damaged.clear();
    }

    pub fn change_track(
        &mut self,
        index: usize,
        player: settings::Player,
        change: impl FnOnce(&mut TrackMix),
    ) {
        let Some(mut next) = self.heard(player).tracks.get(index).copied() else {
            return;
        };
        change(&mut next);
        let mute = player.mute_full_mix;
        change_track(&self.kinds, &mut self.mix, mute, index, next);
        self.mix_unsaved = true;
    }

    pub fn frame(&self) -> f64 {
        frame_secs(self.clip.fps)
    }

    pub fn position(&self) -> f64 {
        if self.scrub.scrubbing() {
            self.scrub.position()
        } else {
            self.media.position()
        }
    }

    pub fn moves(&self) -> bool {
        self.media.playing() || self.scrub.scrubbing() || self.scrub.settles_at().is_some()
    }

    pub fn measured(&mut self, duration: f64, readable: Vec<bool>) {
        self.cut = self.cut.fitted(self.duration, duration);
        self.duration = duration;
        self.zoom = self.zoom.fitted(duration);
        self.readable = readable;
    }

    pub fn copy_of(&mut self, what: CopyOf) -> (&mut bool, &mut Option<Localized>) {
        match what {
            CopyOf::Clip => (&mut self.copied, &mut self.error),
            CopyOf::Export => (&mut self.export.copied, &mut self.export.error),
            CopyOf::Shared => (&mut self.export.copied, &mut self.error),
        }
    }

    pub fn toggle(&mut self, at_cut_end: AtCutEnd) {
        if self.scrub.scrubbing() {
            return;
        }
        if self.media.playing() {
            return self.media.pause();
        }
        let from = at_cut_end.play_from(self.cut, self.media.position(), self.frame());
        if let Some(from) = from {
            self.media.seek(from);
        }
        self.before = self.media.position();
        self.media.play();
    }

    pub fn seek(&mut self, seconds: f64) {
        if self.scrub.scrubbing() {
            return;
        }
        self.go_to(seconds);
        self.zoom = self.zoom.showing(self.before);
    }

    fn go_to(&mut self, seconds: f64) {
        self.media.seek(seconds.clamp(0.0, self.duration.max(0.0)));
        self.before = self.media.position();
    }

    // The playhead stays in sight, except after someone looked away from it.
    fn follow(&mut self, before: f64, now: f64) {
        if self.zoom.shows(before) {
            self.zoom = self.zoom.showing(now);
        }
    }

    pub fn move_edge(&mut self, edge: CutEdge, seconds: f64) {
        let seconds = if seconds < self.duration {
            image_at(seconds, self.clip.fps)
        } else {
            self.duration
        };
        self.cut = self.cut.moved(edge, seconds, self.duration);
    }

    pub fn edge_time(&self, edge: CutEdge) -> String {
        precise_time(self.cut.edge(edge), self.clip.fps)
    }

    pub fn type_edge(&mut self, edge: CutEdge, typed: &str) {
        if typed.trim() == self.edge_time(edge) {
            return;
        }
        if let Some(seconds) = typed_time(typed) {
            self.move_edge(edge, nearest_image(seconds, self.clip.fps));
            self.seek(self.cut.edge(edge));
        }
    }

    // The picture follows the edge, to show where the extract begins or ends.
    pub fn drag_edge(&mut self, edge: CutEdge, seconds: f64, now: Instant) {
        self.move_edge(edge, seconds);
        let seconds = self.cut.edge(edge);
        if self.cut_held {
            self.scrub.move_to(&mut self.media, seconds, now);
        } else {
            self.cut_held = true;
            self.scrub.start(&mut self.media, seconds, now);
        }
    }

    // A clip that was playing does not go on past the end it was given.
    pub fn drop_edge(&mut self, at_cut_end: AtCutEnd, now: Instant) {
        if std::mem::take(&mut self.cut_held) {
            let from = at_cut_end.play_from(self.cut, self.scrub.position(), self.frame());
            if let Some(from) = from.filter(|_| self.scrub.resumes()) {
                self.scrub.move_to(&mut self.media, from, now);
            }
            self.scrub.end(&mut self.media);
        }
    }

    pub fn tick(&mut self, at_cut_end: AtCutEnd, now: Instant) {
        self.scrub.tick(&mut self.media, now);
        let position = self.position();
        let before = std::mem::replace(&mut self.before, position);
        if self.media.playing() {
            self.follow(before, position);
            self.jump(at_cut_end.after(self.cut, before, position));
        }
    }

    pub fn ended(&mut self, at_cut_end: AtCutEnd) {
        if !self.scrub.scrubbing() {
            self.jump(at_cut_end.after_the_clip(self.cut, self.duration));
        }
    }

    fn jump(&mut self, jump: Option<Jump>) {
        let from = self.media.position();
        match jump {
            None => return,
            Some(Jump::StopAt(seconds)) => {
                self.media.pause();
                self.go_to(seconds);
            }
            Some(Jump::PlayFrom(seconds)) => {
                self.go_to(seconds);
                self.media.play();
            }
        }
        self.follow(from, self.before);
    }
}

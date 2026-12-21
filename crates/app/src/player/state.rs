use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use palaclips_app_core::AppCore;
use palaclips_app_core::clips::{ClipMix, TrackMix};
use palaclips_app_core::export::{ExportFinished, ExportInput};
use palaclips_app_core::i18n::Language;
use palaclips_app_core::settings;
use palaclips_app_core::view::cut::{AtCutEnd, Cut, CutEdge, Jump, frame_secs};
use palaclips_app_core::view::extract::Extract;
use palaclips_app_core::view::mix::{change_track, heard_mix, opening_mix};
use palaclips_app_core::view::scrub::{ScrubMedia, ScrubSession};
use palaclips_app_core::view::tracks::kind_of_title;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::{Localized, TrackKind};
use palaclips_engine::library::Clip;
use slint::Image;

use super::media::Media;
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Troubles {
    pub no_output: bool,
    pub unreadable_image: bool,
    pub incomplete: bool,
}

#[derive(Default)]
pub enum Wave {
    #[default]
    Waiting,
    Read {
        peaks: Vec<u8>,
        picture: Image,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum CopyOf {
    Clip,
    Export,
}

// An action that succeeds leaves the failure of another one on the page.
pub fn keep_error<T>(slot: &mut Option<Localized>, answer: Result<T, Localized>) -> Option<T> {
    answer.map_err(|error| *slot = Some(error)).ok()
}

#[derive(Default)]
pub struct Export {
    pub running: bool,
    // Read by the thread that starts the export too: the clip may be closed before its number is known.
    pub cancelled: Arc<AtomicBool>,
    pub id: Option<u32>,
    // An export may end before the page has learnt its number.
    pub ended: Vec<ExportFinished>,
    pub progress: f64,
    pub path: Option<String>,
    pub error: Option<Localized>,
    pub warnings: Vec<Localized>,
    pub copied: bool,
}

impl Export {
    pub fn started() -> Self {
        Self {
            running: true,
            ..Self::default()
        }
    }

    // Gives back the errors of the exports of other clips that ended in the meantime.
    pub fn numbered(&mut self, id: u32) -> Vec<Localized> {
        self.id = Some(id);
        let ended = std::mem::take(&mut self.ended);
        let (own, others): (Vec<_>, Vec<_>) = ended.into_iter().partition(|ended| ended.id == id);
        if let Some(finished) = own.into_iter().next() {
            self.finish(finished);
        }
        let others = others.into_iter();
        others.flat_map(ExportFinished::trouble).collect()
    }

    pub fn finish(&mut self, finished: ExportFinished) {
        *self = Self {
            error: finished.failure().cloned(),
            path: finished.path,
            warnings: finished.warnings,
            ..Self::default()
        };
    }
}

pub struct Opened {
    pub id: u64,
    pub clip: Clip,
    pub kinds: Vec<TrackKind>,
    pub mix: ClipMix,
    pub mix_unsaved: bool,
    pub duration: f64,
    pub cut: Cut,
    pub cut_held: bool,
    pub media: Media,
    pub surface: Option<Surface>,
    pub plays: bool,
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
            cut: Cut::whole(clip.duration_secs),
            cut_held: false,
            media: Media::default(),
            surface: None,
            plays,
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
        self.readable = readable;
    }

    pub fn copy_of(&mut self, what: CopyOf) -> (&mut bool, &mut Option<Localized>) {
        match what {
            CopyOf::Clip => (&mut self.copied, &mut self.error),
            CopyOf::Export => (&mut self.export.copied, &mut self.export.error),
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
        self.media.seek(seconds.clamp(0.0, self.duration.max(0.0)));
        self.before = self.media.position();
    }

    pub fn move_edge(&mut self, edge: CutEdge, seconds: f64) {
        self.cut = self.cut.moved(edge, seconds, self.duration);
    }

    // The picture follows the start of the cut, to show what the extract begins with.
    pub fn drag_edge(&mut self, edge: CutEdge, seconds: f64, now: Instant) {
        self.move_edge(edge, seconds);
        if edge == CutEdge::End {
            return;
        }
        let start = self.cut.start;
        if self.cut_held {
            self.scrub.move_to(&mut self.media, start, now);
        } else {
            self.cut_held = true;
            self.scrub.start(&mut self.media, start, now);
        }
    }

    pub fn drop_edge(&mut self) {
        if std::mem::take(&mut self.cut_held) {
            self.scrub.end(&mut self.media);
        }
    }

    pub fn tick(&mut self, at_cut_end: AtCutEnd, now: Instant) {
        self.scrub.tick(&mut self.media, now);
        let position = self.position();
        let before = std::mem::replace(&mut self.before, position);
        if self.media.playing() {
            self.jump(at_cut_end.after(self.cut, before, position));
        }
    }

    pub fn ended(&mut self, at_cut_end: AtCutEnd) {
        if !self.scrub.scrubbing() {
            self.jump(at_cut_end.after_the_clip(self.cut, self.duration));
        }
    }

    fn jump(&mut self, jump: Option<Jump>) {
        match jump {
            None => {}
            Some(Jump::StopAt(seconds)) => {
                self.media.pause();
                self.seek(seconds);
            }
            Some(Jump::PlayFrom(seconds)) => {
                self.seek(seconds);
                self.media.play();
            }
        }
    }
}

use std::path::Path;
use std::rc::Rc;

use palaclips_app_core::i18n::{Language, phrase, render, text};
use palaclips_app_core::status::{ActiveAlert, AppStatus};
use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::{fixed_in, sentence};
use palaclips_app_core::view::format::{UNKNOWN, bytes, clock, relative_time};
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::performance::{
    Measures, capture_cells, encoder_name, engine_cell, lacks_encoder,
};
use palaclips_app_core::view::status::{
    HintWord, QualitySummary, ReplayPhase, TrackTone, clip_description, clip_name, countdown,
    fell_back, save_key, short_path, source_mode, source_name, track_state_key, track_tone,
};
use palaclips_app_core::view::tracks::{TrackColor, app_order, kind_of_title, track_color};
use palaclips_engine::EngineConfig;
use palaclips_engine::events::{EngineState, Severity, TrackKind};
use palaclips_engine::library::ClipSummary;
use slint::{Image, ModelRc, VecModel};

use crate::icons::Pixels;
use crate::ui::{
    AlertRow, ClipCard, DiskCell, Gravity, PerformanceCells, Quality, RecordingCell, ReplayCell,
    SourceCell, TrackIcon, TrackRow, Witness,
};

pub const FIRST_APPLICATION_COLOR: i32 = 3;

pub struct Scene<'a> {
    pub language: Language,
    pub status: &'a AppStatus,
    pub config: &'a EngineConfig,
    pub phase: ReplayPhase,
}

pub struct Picture {
    pub clip: ClipSummary,
    pub image: Image,
}

impl Scene<'_> {
    pub fn replay(&self, quality: Option<QualitySummary>, now_ms: u64) -> ReplayCell {
        let armed = self.phase == ReplayPhase::Armed;
        let total = f64::from(self.config.replay.duration_secs);
        let ends_at = self.status.clip_ends_at_ms;
        ReplayCell {
            witness: match self.phase {
                ReplayPhase::Armed => Witness::Armed,
                ReplayPhase::Error => Witness::Failed,
                _ => Witness::Idle,
            },
            phase: self.text(self.phase.name_key()),
            armed,
            busy: self.phase.busy(),
            buffered: clock(self.status.buffered_secs.min(total)).into(),
            total: clock(total).into(),
            memory: bytes(self.language, self.status.buffer_bytes, 0).into(),
            quality: quality.map(Quality::from).unwrap_or_default(),
            countdown: ends_at
                .map(|ends_at| countdown(ends_at, now_ms))
                .unwrap_or_default()
                .into(),
            save: self.text(save_key(ends_at.is_some())),
            toggle: self.text(self.phase.toggle_key()),
        }
    }

    pub fn recording(&self, quality: Option<QualitySummary>, pending: bool) -> RecordingCell {
        RecordingCell {
            running: self.status.state == EngineState::Recording,
            locked: pending || self.phase.busy(),
            elapsed: clock(self.status.recording_secs).into(),
            size: bytes(self.language, self.status.recording_bytes, 0).into(),
            quality: quality.map(Quality::from).unwrap_or_default(),
        }
    }

    pub fn source(&self) -> SourceCell {
        SourceCell {
            name: source_name(self.language, self.status, self.config).into(),
            mode: self
                .status
                .capture
                .as_ref()
                .map_or_else(
                    || text(self.language, "status.captureStopped"),
                    |capture| source_mode(self.language, capture.source_mode),
                )
                .into(),
            fell_back: fell_back(self.status),
        }
    }

    pub fn disk(&self, storage: Option<&StorageStatus>) -> DiskCell {
        let Some(storage) = storage else {
            return DiskCell {
                free: UNKNOWN.into(),
                ..Default::default()
            };
        };
        DiskCell {
            free: bytes(self.language, storage.free_bytes, 0).into(),
            folder: storage.clips_dir.as_str().into(),
            short_folder: short_path(&storage.clips_dir).into(),
        }
    }

    pub fn alerts(&self, visible: &[&ActiveAlert]) -> Vec<AlertRow> {
        visible
            .iter()
            .map(|alert| AlertRow {
                code: alert.text.code.into(),
                gravity: match alert.severity {
                    Severity::Info => Gravity::Info,
                    Severity::Warning => Gravity::Warning,
                    Severity::Error => Gravity::Error,
                },
                text: sentence(&render(self.language, &alert.text)).into(),
                fix: fixed_in(alert.text.code)
                    .map(|destination| {
                        let page = text(self.language, destination.name_key());
                        phrase(self.language, "alerts.open", &[("page", page.into())])
                    })
                    .unwrap_or_default()
                    .into(),
            })
            .collect()
    }

    pub fn tracks(&self) -> Vec<TrackRow> {
        let order = app_order(&self.config.audio);
        self.status
            .tracks
            .iter()
            .enumerate()
            .map(|(index, track)| TrackRow {
                number: format!("{:02}", index + 1).into(),
                title: track.title.as_str().into(),
                source: track.source.as_deref().unwrap_or_default().into(),
                icon: match track.kind {
                    TrackKind::Mix => TrackIcon::Mix,
                    TrackKind::Microphone => TrackIcon::Microphone,
                    TrackKind::Game => TrackIcon::Game,
                    TrackKind::Application => TrackIcon::Application,
                },
                color: color_index(track_color(track.kind, &track.title, &order)),
                state: track
                    .state
                    .map_or_else(|| UNKNOWN.into(), |state| self.text(track_state_key(state))),
                tone: track_tone(track.state).into(),
            })
            .collect()
    }

    pub fn clips(
        &self,
        pictures: &[Picture],
        fresh: Option<&str>,
        calendar: &Calendar,
    ) -> Vec<ClipCard> {
        let audio = &self.config.audio;
        let order = app_order(audio);
        pictures
            .iter()
            .map(|Picture { clip, image }| {
                let tracks: Vec<i32> = clip
                    .tracks
                    .iter()
                    .map(|title| {
                        let kind = kind_of_title(title, Some(audio));
                        color_index(track_color(kind, title, &order))
                    })
                    .collect();
                ClipCard {
                    path: clip.path.as_str().into(),
                    name: clip_name(self.language, clip).into(),
                    age: relative_time(
                        self.language,
                        &calendar.zone,
                        clip.modified_ms,
                        calendar.now_ms,
                    )
                    .into(),
                    duration: clock(clip.duration_secs).into(),
                    description: clip_description(calendar, clip).into(),
                    thumbnail: image.clone(),
                    tracks: ModelRc::from(Rc::new(VecModel::from(tracks))),
                    fresh: fresh == Some(clip.path.as_str()),
                }
            })
            .collect()
    }

    pub fn performance(&self, measures: Option<&Measures>) -> PerformanceCells {
        let engine = engine_cell(self.language, measures);
        let capture = measures.and_then(|measures| measures.capture.as_ref());
        let lacks_encoder = lacks_encoder(&self.status.alerts);
        let cells = PerformanceCells {
            unknown: UNKNOWN.into(),
            cpu: engine.cpu.into(),
            cpu_max: engine.cpu_max.unwrap_or_default().into(),
            memory: engine.memory.into(),
            measured: measures.is_some(),
            lacks_encoder,
            encoder: encoder_name(self.language, capture, lacks_encoder, self.phase).into(),
            ..Default::default()
        };
        match measures.and_then(|measures| capture_cells(self.language, measures)) {
            None => cells,
            Some(shown) => PerformanceCells {
                capturing: true,
                buffer: shown.buffer.into(),
                buffered: shown.buffered.into(),
                size: shown.size.into(),
                lag: shown.lag.into(),
                repeated: shown.repeated.into(),
                late: shown.late.into(),
                late_last_minute: shown.late_last_minute.into(),
                ..cells
            },
        }
    }

    fn text(&self, key: &str) -> slint::SharedString {
        text(self.language, key).into()
    }
}

impl From<TrackTone> for crate::ui::TrackTone {
    fn from(tone: TrackTone) -> Self {
        match tone {
            TrackTone::Active => Self::Active,
            TrackTone::Faint => Self::Faint,
            TrackTone::Warning => Self::Warning,
        }
    }
}

impl From<HintWord> for crate::ui::HintWord {
    fn from(word: HintWord) -> Self {
        Self {
            text: word.text.into(),
            key: word.key,
        }
    }
}

impl From<QualitySummary> for Quality {
    fn from(quality: QualitySummary) -> Self {
        Self {
            format: quality.format.into(),
            size: quality.size.into(),
            label: quality.label.into(),
        }
    }
}

pub fn same_card(a: &ClipCard, b: &ClipCard) -> bool {
    use slint::Model;
    a.tracks.iter().eq(b.tracks.iter())
        && *a
            == ClipCard {
                tracks: a.tracks.clone(),
                ..b.clone()
            }
}

pub fn thumbnail(clip: &ClipSummary) -> Option<Pixels> {
    let path = clip.thumbnail.as_deref()?;
    let read = std::fs::read(Path::new(path)).map_err(|error| error.to_string());
    let image = read.and_then(|bytes| {
        Image::load_from_data(&bytes, Some("jpg")).map_err(|error| error.to_string())
    });
    match image {
        Ok(image) => image.to_rgba8(),
        Err(error) => {
            tracing::warn!(%error, path, "vignette illisible");
            None
        }
    }
}

fn color_index(color: TrackColor) -> i32 {
    match color {
        TrackColor::Mix => 0,
        TrackColor::Microphone => 1,
        TrackColor::Game => 2,
        TrackColor::Application(slot) => FIRST_APPLICATION_COLOR + slot as i32,
    }
}

#[cfg(test)]
mod tests;

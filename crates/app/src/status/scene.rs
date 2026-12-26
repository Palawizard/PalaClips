use palaclips_app_core::actions::replay_toggle;
use palaclips_app_core::i18n::{Language, phrase, text};
use palaclips_app_core::status::{ActiveAlert, AppStatus};
use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::{fix_label, message, to_fix};
use palaclips_app_core::view::format::{
    UNKNOWN, bytes, clock, read_together, relative_time, track_number,
};
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::labels::{recording_action_key, recording_title_key};
use palaclips_app_core::view::performance::{
    Measures, capture_cells, encoder_name, engine_cell, lacks_encoder,
};
use palaclips_app_core::view::status::{
    HintWord, QualitySummary, ReplayMark, ReplayPhase, TrackTone, clip_description, clip_name,
    countdown, fell_back, save_key, short_path, source_mode, source_name, track_state_key,
    track_tone,
};
use palaclips_app_core::view::tracks::{running_order, track_color};
use palaclips_engine::EngineConfig;
use palaclips_engine::events::{EngineState, Severity};
use palaclips_engine::library::ClipSummary;

use crate::pictures::Pictures;
use crate::tiles::{color_index, icon_of, track_colors};
use crate::ui::{
    AlertRow, ClipCard, DiskCell, Gravity, PerformanceCells, Quality, RecordingCell, ReplayCell,
    SourceCell, TrackRow,
};

pub struct Scene<'a> {
    pub language: Language,
    pub status: &'a AppStatus,
    pub config: &'a EngineConfig,
    pub phase: ReplayPhase,
}

impl Scene<'_> {
    pub fn replay(&self, quality: Option<QualitySummary>, now_ms: u64) -> ReplayCell {
        let armed = self.phase == ReplayPhase::Armed;
        let total = f64::from(self.config.replay.duration_secs);
        let ends_at = self.status.clip_ends_at_ms;
        ReplayCell {
            mark: self.phase.mark().into(),
            phase: self.text(self.phase.name_key()),
            armed,
            busy: self.phase.busy(),
            buffered: clock(self.status.buffered_secs.min(total)).into(),
            total: clock(total).into(),
            quality: quality.map(Quality::from).unwrap_or_default(),
            countdown: ends_at
                .map(|ends_at| countdown(ends_at, now_ms))
                .unwrap_or_default()
                .into(),
            save: self.text(save_key(ends_at.is_some())),
            toggle: self.text(self.phase.toggle_key()),
            toggle_refused: replay_toggle(self.status.state)
                .refused(self.status.state)
                .map(|refused| message(self.language, &refused.localized()))
                .unwrap_or_default()
                .into(),
        }
    }

    pub fn recording(&self, quality: Option<QualitySummary>, pending: bool) -> RecordingCell {
        let running = self.status.state == EngineState::Recording;
        let elapsed = clock(self.status.recording_secs);
        let size = bytes(self.language, self.status.recording_bytes, 0);
        RecordingCell {
            running,
            locked: pending || self.phase.busy(),
            title: self.text(recording_title_key(running)),
            action: self.text(recording_action_key(running)),
            label: read_together(self.language, &[&elapsed, &size]).into(),
            elapsed: elapsed.into(),
            size: size.into(),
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
            .map(|alert| (alert, to_fix(&alert.text)))
            .map(|(alert, code)| AlertRow {
                key: alert.key().into(),
                code: code.into(),
                gravity: match alert.severity {
                    Severity::Info => Gravity::Info,
                    Severity::Warning => Gravity::Warning,
                    Severity::Error => Gravity::Error,
                },
                text: message(self.language, &alert.text).into(),
                fix: fix_label(self.language, code).unwrap_or_default().into(),
            })
            .collect()
    }

    pub fn tracks(&self) -> Vec<TrackRow> {
        let order = running_order(&self.status.tracks);
        self.status
            .tracks
            .iter()
            .enumerate()
            .map(|(index, track)| TrackRow {
                number: track_number(index).into(),
                title: track.title.as_str().into(),
                source: track.source.as_deref().unwrap_or_default().into(),
                icon: icon_of(track.kind),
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
        clips: &[ClipSummary],
        pictures: &Pictures,
        fresh: Option<&str>,
        calendar: &Calendar,
    ) -> Vec<ClipCard> {
        let audio = &self.config.audio;
        let cards = clips.iter().map(|clip| {
            let picture = pictures.of(&clip.into());
            ClipCard {
                path: clip.path.as_str().into(),
                name: clip_name(clip).into(),
                age: relative_time(
                    self.language,
                    &calendar.zone,
                    clip.modified_ms,
                    calendar.now_ms,
                )
                .into(),
                duration: clock(clip.duration_secs).into(),
                description: clip_description(calendar, clip).into(),
                actions: phrase(
                    self.language,
                    "gallery.actions",
                    &[("name", clip_name(clip).into())],
                )
                .into(),
                thumbnail: picture.image,
                waiting: picture.waits,
                tracks: track_colors(&clip.tracks, audio),
                fresh: fresh == Some(clip.path.as_str()),
            }
        });
        cards.collect()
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

impl From<ReplayMark> for crate::ui::ReplayMark {
    fn from(mark: ReplayMark) -> Self {
        match mark {
            ReplayMark::Disarmed => Self::Disarmed,
            ReplayMark::Armed => Self::Armed,
            ReplayMark::Recording => Self::Recording,
            ReplayMark::Failed => Self::Failed,
        }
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

#[cfg(test)]
mod tests;

use std::path::Path;
use std::rc::Rc;

use palaclips_app_core::i18n::{Language, phrase, render, text};
use palaclips_app_core::status::{ActiveAlert, AppStatus};
use palaclips_app_core::system::StorageStatus;
use palaclips_app_core::view::alerts::fixed_in;
use palaclips_app_core::view::format::{UNKNOWN, bytes, clock, relative_time};
use palaclips_app_core::view::gallery::Calendar;
use palaclips_app_core::view::leave_guard::PendingChange;
use palaclips_app_core::view::performance::{
    Measures, capture_cells, encoder_name, engine_cell, lacks_encoder,
};
use palaclips_app_core::view::status::{
    ReplayPhase, clip_description, clip_name, countdown, fell_back, short_path, source_mode,
    source_name, track_state_key,
};
use palaclips_app_core::view::tracks::{TrackColor, kind_of_title, track_color};
use palaclips_engine::EngineConfig;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::{EngineState, Severity, TrackKind, TrackState};
use palaclips_engine::library::ClipSummary;
use slint::{Image, ModelRc, VecModel};

use crate::icons::Pixels;
use crate::ui::{
    AlertRow, ClipCard, DiskCell, Gravity, LeaveRequest, PerformanceCells, Quality, RecordingCell,
    ReplayCell, SourceCell, TrackIcon, TrackRow, Witness,
};

const FIRST_APPLICATION_COLOR: i32 = 3;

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
    pub fn replay(&self, quality: Option<String>, now_ms: u64) -> ReplayCell {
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
            quality: self.quality(quality.as_ref()),
            countdown: ends_at
                .map(|ends_at| countdown(ends_at, now_ms))
                .unwrap_or_default()
                .into(),
            save: self.text(if ends_at.is_some() {
                "status.extend"
            } else {
                "status.save"
            }),
            toggle: self.text(if armed || self.phase == ReplayPhase::Disarming {
                "status.disarm"
            } else {
                "status.arm"
            }),
        }
    }

    pub fn recording(&self, quality: Option<String>, pending: bool) -> RecordingCell {
        RecordingCell {
            running: self.status.state == EngineState::Recording,
            locked: pending || self.phase.busy(),
            elapsed: clock(self.status.recording_secs).into(),
            size: bytes(self.language, self.status.recording_bytes, 0).into(),
            quality: self.quality(quality.as_ref()),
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
                text: render(self.language, &alert.text).into(),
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
                warns: matches!(
                    track.state,
                    Some(TrackState::Silent | TrackState::Unavailable)
                ),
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

    fn quality(&self, summary: Option<&String>) -> Quality {
        let Some(summary) = summary else {
            return Quality::default();
        };
        let (format, size) = summary.rsplit_once(' ').unwrap_or((summary, ""));
        Quality {
            format: format.into(),
            size: size.into(),
            label: phrase(
                self.language,
                "status.qualityLink",
                &[("summary", summary.as_str().into())],
            )
            .into(),
        }
    }

    fn text(&self, key: &str) -> slint::SharedString {
        text(self.language, key).into()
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

pub fn empty_hint(language: Language, has_keys: bool) -> (String, String) {
    if !has_keys {
        return (text(language, "clips.emptyNoKeys"), String::new());
    }
    let hint = text(language, "clips.emptyWithKeys");
    match hint.split_once("{keys}") {
        Some((before, after)) => (before.to_owned(), after.to_owned()),
        None => (hint, String::new()),
    }
}

pub fn leave_request(language: Language, changes: Option<&[PendingChange]>) -> LeaveRequest {
    let Some(changes) = changes else {
        return LeaveRequest::default();
    };
    let restarts = changes.iter().any(|change| change.restarts);
    let recording = changes.iter().any(|change| change.recording);
    let names: Vec<String> = changes
        .iter()
        .map(|change| text(language, change.page))
        .collect();
    let pages = match names.split_last() {
        Some((last, first)) if !first.is_empty() => phrase(
            language,
            "leave.list",
            &[
                ("first", first.join(", ").into()),
                ("last", last.as_str().into()),
            ],
        ),
        _ => names.concat(),
    };
    LeaveRequest {
        open: true,
        pages: phrase(
            language,
            "leave.pages",
            &[("count", names.len().into()), ("pages", pages.into())],
        )
        .into(),
        warning: if recording {
            text(language, "settings.restartAfterRecording").into()
        } else if restarts {
            text(language, "settings.restartWarning").into()
        } else {
            Default::default()
        },
        apply: text(
            language,
            if restarts && !recording {
                "leave.applyRestart"
            } else {
                "settings.apply"
            },
        )
        .into(),
        restarts,
        applying: false,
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

fn app_order(audio: &AudioSettings) -> Vec<String> {
    audio
        .app_tracks
        .iter()
        .filter(|track| track.enabled)
        .map(|track| track.label.clone())
        .collect()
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

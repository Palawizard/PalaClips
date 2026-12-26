use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::path::Path;

use palaclips_engine::library::{CompressCodec, CompressPlan, MIN_VIDEO_KBPS, Quality, SourceInfo};

use crate::compress::{CompressJob, JobState, PlanView};
use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::choices::{Offer, named};
use crate::view::drafts::{BYTES_PER_MB, Draft, Preset, file_name};
use crate::view::format::{bytes, clock, number, percent, read_together};

pub const FREE_MB: RangeInclusive<i32> = 1..=10_000;
pub const VIDEO_KBPS: RangeInclusive<i32> = MIN_VIDEO_KBPS as i32..=200_000;
const HEIGHTS: [u32; 5] = [2160, 1440, 1080, 720, 480];
const CODECS: [CompressCodec; 2] = [CompressCodec::H264, CompressCodec::Av1];

fn megabytes(language: Language, value: f64) -> String {
    let value = number(language, value, 0);
    phrase(language, "units.mb", &[("value", value.into())])
}

pub fn target(language: Language, target_bytes: u64) -> String {
    let gigabyte = BYTES_PER_MB as u64 * 1_000;
    if target_bytes >= gigabyte && target_bytes.is_multiple_of(gigabyte) {
        let value = number(language, (target_bytes / gigabyte) as f64, 0);
        return phrase(language, "units.gb", &[("value", value.into())]);
    }
    megabytes(language, target_bytes as f64 / BYTES_PER_MB)
}

fn height_text(language: Language, height: u32) -> String {
    phrase(language, "units.height", &[("value", height.into())])
}

fn rate_text(language: Language, fps: f64) -> String {
    let value = number(language, fps, 0);
    phrase(language, "units.fps", &[("value", value.into())])
}

fn estimate(language: Language, size: u64) -> String {
    let size = bytes(language, size, 2);
    phrase(language, "compress.estimate", &[("size", size.into())])
}

pub fn preset_choices(language: Language) -> Vec<Offer<Preset>> {
    let label = |preset: Preset| {
        let name = match preset {
            Preset::Discord => "compress.presets.discord",
            Preset::NitroBasic => "compress.presets.nitroBasic",
            Preset::Nitro => "compress.presets.nitro",
            Preset::Other => "compress.presets.other",
        };
        let name = text(language, name);
        match preset.megabytes() {
            None => name,
            Some(size) => {
                let size = target(language, u64::from(size) * BYTES_PER_MB as u64);
                let params = [("size", size.into()), ("name", name.into())];
                phrase(language, "compress.presetLabel", &params)
            }
        }
    };
    let offers = Preset::ALL.into_iter();
    offers
        .map(|preset| Offer::new(preset, label(preset)))
        .collect()
}

pub fn codec_choices(language: Language) -> Vec<Offer<CompressCodec>> {
    named(language, &CODECS, |codec| match codec {
        CompressCodec::H264 => "codecs.h264",
        CompressCodec::Av1 => "codecs.av1",
    })
}

pub fn codec_help(language: Language, codec: CompressCodec) -> String {
    match codec {
        CompressCodec::H264 => String::new(),
        CompressCodec::Av1 => text(language, "compress.av1Warning"),
    }
}

pub fn height_choices(language: Language, source: &SourceInfo) -> Vec<Offer<u32>> {
    let lower = HEIGHTS.into_iter().filter(|height| *height < source.height);
    std::iter::once(source.height)
        .chain(lower)
        .map(|height| Offer::new(height, height_text(language, height)))
        .collect()
}

pub fn rate_choices(language: Language, source: &SourceInfo) -> Vec<Offer<u32>> {
    let rates = source.rates().into_iter();
    rates
        .map(|fps| Offer::new(fps, rate_text(language, fps.into())))
        .collect()
}

pub fn start_label(language: Language, ready: usize) -> String {
    phrase(language, "compress.start", &[("count", ready.into())])
}

// Where the files will be written, known before they are.
pub fn destination<'a>(language: Language, sources: impl Iterator<Item = &'a str>) -> String {
    let folders: BTreeSet<_> = sources
        .filter_map(|source| Path::new(source).parent())
        .collect();
    let mut folders = folders.into_iter();
    match (folders.next(), folders.next()) {
        (None, _) => String::new(),
        (Some(folder), None) => {
            let folder = folder.to_string_lossy();
            phrase(language, "compress.beside", &[("folder", folder.into())])
        }
        _ => text(language, "compress.besideEach"),
    }
}

pub fn remove_label(language: Language, name: &str) -> String {
    phrase(language, "compress.remove", &[("name", name.into())])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Estimate {
    Within { size: String, quality: Quality },
    Over(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftPlan {
    None,
    Copied(String),
    Encoded(CompressPlan, Estimate),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftLine {
    pub details: String,
    pub hdr: bool,
    pub range: String,
    pub error: String,
    pub plan: DraftPlan,
}

impl DraftLine {
    // The whole row as one sentence, for a screen reader.
    pub fn said(&self, language: Language, name: &str) -> String {
        let hdr = self.hdr.then(|| text(language, "compress.hdr"));
        let plan = match &self.plan {
            DraftPlan::None => Vec::new(),
            DraftPlan::Copied(size) => vec![text(language, "compress.copyPlan"), size.clone()],
            DraftPlan::Encoded(_, Estimate::Over(warning)) => vec![warning.clone()],
            DraftPlan::Encoded(_, Estimate::Within { size, quality }) => {
                vec![size.clone(), quality_label(language, *quality)]
            }
        };
        let hdr = hdr.as_deref().unwrap_or_default();
        let mut parts = vec![name, &self.details, hdr, &self.range, &self.error];
        parts.extend(plan.iter().map(String::as_str));
        read_together(language, &parts)
    }
}

pub fn draft_line(language: Language, draft: &Draft, target_bytes: u64) -> DraftLine {
    let source = draft.source.as_ref();
    let error = draft.error.as_ref();
    let details = match source {
        Some(source) => source_text(language, source),
        None if error.is_none() => text(language, "compress.probing"),
        None => String::new(),
    };
    DraftLine {
        details,
        hdr: source.is_some_and(|source| source.hdr),
        range: source.map_or_else(String::new, |source| range_text(language, draft, source)),
        error: error.map_or_else(String::new, |error| message(language, error)),
        plan: draft.view.as_ref().map_or(DraftPlan::None, |view| {
            // The plan shown is not for this target yet.
            let target_bytes = (!draft.is_planning()).then_some(target_bytes);
            draft_plan(language, view, target_bytes)
        }),
    }
}

fn source_text(language: Language, source: &SourceInfo) -> String {
    let params = [
        ("width", source.width.into()),
        ("height", source.height.into()),
        ("fps", rate_text(language, source.fps).into()),
        ("duration", clock(source.duration_secs).into()),
        ("size", bytes(language, source.size_bytes, 0).into()),
    ];
    phrase(language, "compress.source", &params)
}

fn range_text(language: Language, draft: &Draft, source: &SourceInfo) -> String {
    if draft.end_secs.is_none() && draft.start_secs <= 0.0 {
        return String::new();
    }
    let end = draft.end_secs.unwrap_or(source.duration_secs);
    let params = [
        ("start", clock(draft.start_secs).into()),
        ("end", clock(end).into()),
    ];
    phrase(language, "compress.range", &params)
}

fn draft_plan(language: Language, view: &PlanView, target_bytes: Option<u64>) -> DraftPlan {
    if let Some(size) = view.plan.copy_bytes {
        return DraftPlan::Copied(estimate(language, size));
    }
    let over = target_bytes.filter(|target| view.estimated_bytes > *target);
    let estimate = match over {
        Some(target_bytes) => {
            let size = target(language, target_bytes);
            let params = [("size", size.into())];
            Estimate::Over(phrase(language, "compress.overTarget", &params))
        }
        None => Estimate::Within {
            size: estimate(language, view.estimated_bytes),
            quality: view.quality,
        },
    };
    DraftPlan::Encoded(view.plan.clone(), estimate)
}

pub fn quality_text(language: Language, quality: Quality) -> String {
    let key = match quality {
        Quality::Good => "compress.quality.good",
        Quality::Fair => "compress.quality.fair",
        Quality::Low => "compress.quality.low",
    };
    text(language, key)
}

pub fn quality_label(language: Language, quality: Quality) -> String {
    let params = [("quality", quality_text(language, quality).into())];
    phrase(language, "compress.qualityLabel", &params)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobLine {
    pub plan: String,
    pub size: String,
    // Why it failed, or what is wrong in the file it made.
    pub message: String,
    pub said: String,
}

pub fn job_line(language: Language, job: &CompressJob) -> JobLine {
    let (stage, size, message) = match &job.state {
        JobState::Queued => (Some("compress.waiting"), String::new(), String::new()),
        // Its progress is read on its own: it would change this sentence all the time.
        JobState::Running { .. } => (None, String::new(), String::new()),
        JobState::Done {
            bytes: size,
            warnings,
            ..
        } => {
            let warnings = warnings.iter().map(|warning| message(language, warning));
            let warnings = warnings.collect::<Vec<_>>().join("\n");
            (Some(done_key(job)), bytes(language, *size, 2), warnings)
        }
        JobState::Failed { error } => (None, String::new(), message(language, error)),
        JobState::Cancelled => (Some("compress.cancelled"), String::new(), String::new()),
    };
    let plan = job_plan(language, job);
    let stage = stage.map(|key| text(language, key)).unwrap_or_default();
    let parts = [file_name(&job.source), &plan, &stage, &size, &message];
    JobLine {
        said: read_together(language, &parts),
        plan,
        size,
        message,
    }
}

fn done_key(job: &CompressJob) -> &'static str {
    if job.is_in_the_clipboard() {
        "compress.handedOver"
    } else {
        "compress.done"
    }
}

fn job_plan(language: Language, job: &CompressJob) -> String {
    let params = [
        ("size", target(language, job.target_bytes).into()),
        ("height", height_text(language, job.plan.height).into()),
        ("fps", rate_text(language, job.plan.fps.into()).into()),
    ];
    phrase(language, "compress.jobPlan", &params)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub percent: String,
    pub attempt: String,
    pub said: String,
}

pub fn progress(language: Language, attempt: u32, fraction: f64) -> Progress {
    let percent = percent(language, fraction * 100.0, 0);
    let params = [
        ("percent", percent.as_str().into()),
        ("attempt", attempt.into()),
    ];
    Progress {
        said: phrase(language, "compress.progress", &params),
        attempt: if attempt > 1 {
            phrase(language, "compress.attempt", &[("attempt", attempt.into())])
        } else {
            String::new()
        },
        percent,
    }
}

// What a screen reader says when a file is ready.
pub fn finished_text(language: Language, job: &CompressJob) -> Option<String> {
    let JobState::Done { bytes: size, .. } = &job.state else {
        return None;
    };
    let params = [
        ("name", file_name(&job.source).into()),
        ("size", bytes(language, *size, 2).into()),
    ];
    Some(phrase(language, "compress.finished", &params))
}

#[cfg(test)]
mod tests;

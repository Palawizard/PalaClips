use palaclips_app_core::compress::{CompressJob, JobState};
use palaclips_app_core::i18n::Language;
use palaclips_app_core::view::choices::Offer;
use palaclips_app_core::view::compress::{
    DraftPlan, Estimate, draft_line, height_choices, job_line, progress, quality_text,
    rate_choices, remove_label,
};
use palaclips_app_core::view::drafts::{Draft, file_name};
use palaclips_engine::library::Quality;
use slint::{Model, ModelRc};

use crate::menus::rows_of;
use crate::pictures::Picture;
use crate::ui::{DraftRow, JobRow, JobStage, MenuRow, QualityTone};

pub fn draft_row(
    language: Language,
    draft: &Draft,
    target_bytes: u64,
    picture: Picture,
) -> DraftRow {
    let line = draft_line(language, draft, target_bytes);
    let mut row = DraftRow {
        key: draft.key as i32,
        name: draft.name.as_str().into(),
        path: draft.path.as_str().into(),
        label: line.said(language, &draft.name).into(),
        remove_label: remove_label(language, &draft.name).into(),
        thumbnail: picture.image,
        waiting: picture.waits,
        details: line.details.into(),
        probing: draft.source.is_none() && draft.error.is_none(),
        hdr: line.hdr,
        range: line.range.into(),
        error: line.error.into(),
        ..DraftRow::default()
    };
    match (line.plan, &draft.source) {
        (DraftPlan::None, _) | (DraftPlan::Encoded(..), None) => {}
        (DraftPlan::Copied(size), _) => row.copied = size.into(),
        (DraftPlan::Encoded(plan, estimate), Some(source)) => {
            row.encoded = true;
            (row.heights, row.height) = choices(&height_choices(language, source), plan.height);
            (row.rates, row.rate) = choices(&rate_choices(language, source), plan.fps);
            row.kbps = plan.video_kbps as i32;
            match estimate {
                Estimate::Over(warning) => row.over = warning.into(),
                Estimate::Within { size, quality } => {
                    row.estimate = size.into();
                    row.quality = quality_text(language, quality).into();
                    row.tone = tone_of(quality);
                }
            }
        }
    }
    row
}

fn choices(offers: &[Offer<u32>], chosen: u32) -> (ModelRc<MenuRow>, i32) {
    let place = offers.iter().position(|offer| offer.value == chosen);
    let rows = rows_of(offers);
    (
        rows.as_slice().into(),
        place.map_or(-1, |place| place as i32),
    )
}

fn tone_of(quality: Quality) -> QualityTone {
    match quality {
        Quality::Good => QualityTone::Good,
        Quality::Fair => QualityTone::Fair,
        Quality::Low => QualityTone::Low,
    }
}

// Two models with the same rows are not equal.
pub fn same_draft(a: &DraftRow, b: &DraftRow) -> bool {
    a.heights.iter().eq(b.heights.iter())
        && a.rates.iter().eq(b.rates.iter())
        && *a
            == DraftRow {
                heights: a.heights.clone(),
                rates: a.rates.clone(),
                ..b.clone()
            }
}

pub fn job_row(language: Language, job: &CompressJob, picture: Picture) -> JobRow {
    let line = job_line(language, job);
    let name = file_name(&job.source);
    let mut row = JobRow {
        id: job.id as i32,
        name: name.into(),
        path: job.source.as_str().into(),
        label: line.said.into(),
        thumbnail: picture.image,
        waiting: picture.waits,
        plan: line.plan.into(),
        stage: stage_of(&job.state),
        underway: !job.is_finished(),
        handed_over: job.is_in_the_clipboard(),
        is_a_copy: job.asked.is_some_and(|asked| asked.copies),
        size: line.size.into(),
        message: line.message.into(),
        ..JobRow::default()
    };
    if job.is_finished() {
        row.remove_label = remove_label(language, name).into();
    }
    if let JobState::Running { attempt, fraction } = job.state {
        let progress = progress(language, attempt, fraction);
        row.done = fraction as f32;
        row.percent = progress.percent.into();
        row.attempt = progress.attempt.into();
        row.said = progress.said.into();
    }
    row
}

fn stage_of(state: &JobState) -> JobStage {
    match state {
        JobState::Queued => JobStage::Waiting,
        JobState::Running { .. } => JobStage::Running,
        JobState::Done { .. } => JobStage::Done,
        JobState::Failed { .. } => JobStage::Failed,
        JobState::Cancelled => JobStage::Cancelled,
    }
}

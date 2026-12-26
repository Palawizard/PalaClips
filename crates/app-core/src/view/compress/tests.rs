use palaclips_engine::events::Localized;

use super::*;
use crate::compress::{ProbeView, preview};
use crate::view::drafts::{CompressOptions, DraftRequest, Drafts};

const TARGET: u64 = 20_000_000;

fn source(height: u32, fps: f64) -> SourceInfo {
    SourceInfo {
        duration_secs: 30.0,
        width: height * 16 / 9,
        height,
        fps,
        hdr: false,
        audio_tracks: Vec::new(),
        size_bytes: 90 * 1024 * 1024,
    }
}

fn plan(video_kbps: u32) -> CompressPlan {
    CompressPlan {
        width: 1920,
        height: 1080,
        fps: 60,
        video_kbps,
        audio_kbps: 128,
        audio_tracks: 1,
        copy_bytes: None,
    }
}

fn planned(request: DraftRequest, source: SourceInfo, plan: CompressPlan) -> Drafts {
    let mut drafts = Drafts::default();
    let key = drafts.add(vec![request])[0].key;
    let probe = ProbeView {
        source,
        thumbnail: None,
    };
    let job = drafts.probed(key, Ok((probe, None))).expect("plan");
    drafts.planned(job.ticket, Ok(preview(plan, CompressCodec::H264, 30.0)));
    drafts
}

fn line(language: Language, drafts: &Drafts) -> DraftLine {
    draft_line(language, &drafts.all()[0], TARGET)
}

fn texts<T>(offers: Vec<Offer<T>>) -> Vec<String> {
    offers.into_iter().map(|offer| offer.text).collect()
}

#[test]
fn the_presets_say_their_size_and_their_name() {
    assert_eq!(
        texts(preset_choices(Language::Fr)),
        [
            "20 Mo · Discord",
            "50 Mo · Nitro Basic",
            "1 Go · Nitro",
            "Autre"
        ]
    );
    assert_eq!(texts(codec_choices(Language::En)), ["H.264", "AV1"]);
    assert_eq!(codec_help(Language::En, CompressCodec::H264), "");
    assert!(codec_help(Language::En, CompressCodec::Av1).contains("AV1"));
}

#[test]
fn a_video_is_never_offered_larger_or_faster_than_it_is() {
    let heights = |height| texts(height_choices(Language::En, &source(height, 60.0)));
    assert_eq!(heights(1080), ["1080p", "720p", "480p"]);
    assert_eq!(heights(1600), ["1600p", "1440p", "1080p", "720p", "480p"]);
    assert_eq!(heights(360), ["360p"]);
    let rates = |fps| texts(rate_choices(Language::En, &source(1080, fps)));
    assert_eq!(rates(240.0), ["60 fps", "30 fps"]);
    assert_eq!(rates(59.94), ["60 fps", "30 fps"]);
    assert_eq!(rates(24.0), ["24 fps"]);
}

#[test]
fn a_clip_says_what_it_is_and_the_part_that_is_kept() {
    let drafts = planned(DraftRequest::default(), source(1080, 60.0), plan(5000));
    let whole = line(Language::En, &drafts);
    assert_eq!(whole.details, "1920×1080 · 60 fps · 00:30 · 90 MB");
    assert_eq!((whole.range.as_str(), whole.hdr), ("", false));
    for (start_secs, end_secs, expected) in [
        (2.0, Some(12.0), "Extrait 00:02 – 00:12"),
        (2.0, None, "Extrait 00:02 – 00:30"),
        (0.0, Some(12.0), "Extrait 00:00 – 00:12"),
    ] {
        let request = DraftRequest {
            start_secs,
            end_secs,
            ..DraftRequest::default()
        };
        let drafts = planned(request, source(1080, 60.0), plan(5000));
        assert_eq!(line(Language::Fr, &drafts).range, expected);
    }
}

#[test]
fn a_clip_being_read_says_so_until_it_is_read_or_fails() {
    let mut drafts = Drafts::default();
    let key = drafts.add(vec![DraftRequest::default()])[0].key;
    let reading = line(Language::En, &drafts);
    assert_eq!(reading.details, "Reading the file…");
    assert_eq!(reading.plan, DraftPlan::None);
    drafts.probed(key, Err(Localized::new("file_missing")));
    let failed = line(Language::En, &drafts);
    assert_eq!(failed.details, "");
    assert_eq!(
        failed.error,
        message(Language::En, &Localized::new("file_missing"))
    );
}

#[test]
fn the_estimate_warns_only_above_the_target() {
    let drafts = planned(DraftRequest::default(), source(1080, 60.0), plan(4000));
    let DraftPlan::Encoded(_, Estimate::Within { size, quality }) =
        line(Language::En, &drafts).plan
    else {
        panic!("the plan fits the target");
    };
    assert!(size.starts_with('≈') && size.ends_with("MB"), "{size}");
    assert_eq!(quality, Quality::Low);
    assert_eq!(
        quality_label(Language::En, quality),
        "Estimated quality: Low"
    );
    let mut drafts = planned(DraftRequest::default(), source(1080, 60.0), plan(9000));
    let over = Estimate::Over("Au-dessus de 20 Mo".into());
    assert_eq!(
        line(Language::Fr, &drafts).plan,
        DraftPlan::Encoded(plan(9000), over)
    );
    drafts.set_options(CompressOptions::default());
    assert!(
        matches!(
            line(Language::Fr, &drafts).plan,
            DraftPlan::Encoded(_, Estimate::Within { .. })
        ),
        "a plan being computed again is not judged"
    );
}

#[test]
fn a_file_already_under_the_target_is_copied() {
    let copied = CompressPlan {
        copy_bytes: Some(5 * 1024 * 1024),
        ..plan(4000)
    };
    let drafts = planned(DraftRequest::default(), source(1080, 60.0), copied);
    assert_eq!(
        line(Language::En, &drafts).plan,
        DraftPlan::Copied("≈ 5 MB".into())
    );
}

fn job(state: JobState) -> CompressJob {
    CompressJob {
        id: 1,
        source: r"C:\Clips\ace.mp4".into(),
        target_bytes: TARGET,
        codec: CompressCodec::H264,
        plan: plan(4000),
        asked: None,
        state,
    }
}

#[test]
fn a_job_says_its_target_then_its_result() {
    let done = JobState::Done {
        path: "out.mp4".into(),
        bytes: 19 * 1024 * 1024,
        attempts: 1,
        warnings: Vec::new(),
    };
    assert_eq!(
        job_line(Language::En, &job(JobState::Queued)).plan,
        "Target 20 MB · 1080p · 60 fps"
    );
    assert_eq!(
        finished_text(Language::En, &job(done.clone())).as_deref(),
        Some("ace.mp4 compressed: 19 MB")
    );
    assert_eq!(finished_text(Language::En, &job(JobState::Cancelled)), None);
    let running = JobState::Running {
        attempt: 1,
        fraction: 0.5,
    };
    for (state, finished) in [
        (JobState::Queued, false),
        (running, false),
        (done, true),
        (JobState::Cancelled, true),
    ] {
        assert_eq!(job(state).is_finished(), finished);
    }
}

#[test]
fn a_screen_reader_hears_each_row_as_one_sentence() {
    let mut hdr = source(1080, 60.0);
    hdr.hdr = true;
    let request = DraftRequest {
        end_secs: Some(12.0),
        ..DraftRequest::default()
    };
    let drafts = planned(request, hdr, plan(9000));
    assert_eq!(
        line(Language::En, &drafts).said(Language::En, "ace.mp4"),
        "ace.mp4, 1920×1080 · 60 fps · 00:30 · 90 MB, HDR, Clip 00:00 – 00:12, Over 20 MB"
    );
    let drafts = planned(DraftRequest::default(), source(1080, 60.0), plan(4000));
    let said = line(Language::En, &drafts).said(Language::En, "ace.mp4");
    assert!(said.ends_with(", Estimated quality: Low"), "{said}");
    let late = Localized::new("compress_starts_late").with("seconds", 0.5);
    let done = JobState::Done {
        path: "out.mp4".into(),
        bytes: 19 * 1024 * 1024,
        attempts: 1,
        warnings: vec![late.clone(), late.clone()],
    };
    let warning = message(Language::En, &late);
    let done = job_line(Language::En, &job(done));
    assert_eq!(done.message, format!("{warning}\n{warning}"));
    assert!(done.said.contains(", Done, 19 MB, "), "{}", done.said);
    for (state, expected) in [
        (JobState::Queued, ", Waiting"),
        (JobState::Cancelled, ", Cancelled"),
        (
            JobState::Running {
                attempt: 1,
                fraction: 0.4,
            },
            "60 fps",
        ),
    ] {
        let said = job_line(Language::En, &job(state)).said;
        assert!(said.starts_with("ace.mp4, Target 20 MB"), "{said}");
        assert!(said.ends_with(expected), "{said}");
    }
}

#[test]
fn only_a_second_try_is_numbered_on_screen() {
    let first = progress(Language::En, 1, 0.426);
    assert_eq!(
        (first.percent.as_str(), first.attempt.as_str()),
        ("43%", "")
    );
    assert_eq!(first.said, "43%, attempt 1");
    assert_eq!(progress(Language::Fr, 2, 1.0).attempt, "Essai 2");
}

#[test]
fn the_folder_of_the_files_is_said_before_they_are_written() {
    let said = |sources: &[&str]| destination(Language::Fr, sources.iter().copied());
    assert_eq!(said(&[]), "");
    let folder = r"Enregistré à côté de l'original, dans D:\Clips";
    assert_eq!(said(&[r"D:\Clips\ace.mp4"]), folder);
    assert_eq!(said(&[r"D:\Clips\ace.mp4", r"D:\Clips\win.mp4"]), folder);
    assert_eq!(
        said(&[r"D:\Clips\ace.mp4", r"C:\Videos\win.mp4"]),
        "Chaque fichier est enregistré à côté de son original"
    );
}

#[test]
fn a_target_of_whole_gigabytes_is_said_in_gigabytes() {
    let said = |megabytes: u64| target(Language::Fr, megabytes * 1_000_000);
    assert_eq!([20, 1_000, 2_000].map(said), ["20 Mo", "1 Go", "2 Go"]);
    assert_eq!(said(1_500), "1\u{202f}500 Mo");
}

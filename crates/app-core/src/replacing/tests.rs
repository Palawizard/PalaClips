use super::*;
use crate::compress::JobState;
use crate::export::{ExportFinished, ExportInput};
use crate::testing::{TestApp, hold};

fn replaces(clip: &Path) -> ExportInput {
    ExportInput {
        path: text(clip),
        name: String::new(),
        replaces: true,
        start_secs: 0.0,
        end_secs: 0.5,
        precise: false,
        tracks: Vec::new(),
        gains: Vec::new(),
        mix: false,
        mix_title: String::new(),
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn export(app: &TestApp, clip: &Path) -> ExportFinished {
    app.shell.clear();
    app.core.start_export(replaces(clip)).expect("export");
    ended(app)
}

fn with_a_clip(name: &str) -> (TestApp, PathBuf, Vec<u8>) {
    let app = TestApp::new(name);
    let clip = app.video_clip("clip");
    app.open_library();
    app.core
        .set_clip_favorite(&text(&clip), true)
        .expect("favorite");
    let before = std::fs::read(&clip).expect("clip");
    (app, clip, before)
}

fn code(finished: &ExportFinished) -> &str {
    finished.error.as_ref().map_or("", |error| error.code)
}

#[test]
fn an_export_that_replaces_its_clip_keeps_its_name_and_its_favorite() {
    let (app, clip, before) = with_a_clip("replace-original");
    let finished = export(&app, &clip);
    assert_eq!(finished.path, Some(text(&clip)), "{:?}", finished.error);
    let shown = app.core.get_clip(&text(&clip)).expect("clip");
    assert!(shown.favorite && shown.duration_secs < 0.8);
    assert_ne!(std::fs::read(&clip).expect("clip"), before);
    assert_eq!(
        app.shell.recycled(),
        [clip.with_file_name("clip_original.mp4")]
    );
    assert_eq!(
        app.core.list_clips(&Default::default()).expect("all").len(),
        1
    );
    let events = app.shell.events();
    let told =
        |event: &AppEvent| matches!(event, AppEvent::ExportReplaces(path) if *path == text(&clip));
    assert!(events.iter().any(told), "the player has to let go of it");
}

#[test]
fn a_clip_that_cannot_be_recycled_stays_and_the_extract_is_kept() {
    let (app, clip, before) = with_a_clip("replace-refused");
    app.shell.refuse_recycle();
    let finished = export(&app, &clip);
    assert_eq!(code(&finished), "replace_no_bin");
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
    assert!(app.core.get_clip(&text(&clip)).expect("clip").favorite);
    let extract = clip.with_file_name("clip_extrait.mp4");
    assert_eq!(finished.path, Some(text(&extract)));
    assert!(app.core.get_clip(&text(&extract)).is_ok());
}

#[test]
fn a_clip_that_waits_to_be_compressed_is_not_replaced() {
    let (app, clip, before) = with_a_clip("replace-queued");
    app.held_job(&text(&clip), JobState::Queued);
    let finished = export(&app, &clip);
    assert_eq!(code(&finished), "replace_in_use");
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
}

#[test]
fn a_replacement_cancelled_while_the_clip_is_held_leaves_only_the_clip() {
    let (app, clip, before) = with_a_clip("replace-cancelled");
    app.held_job(&text(&clip), JobState::Queued);
    let id = app.core.start_export(replaces(&clip)).expect("export");
    app.shell
        .wait_for(|event| matches!(event, AppEvent::ExportReplaces(_)));
    app.core.cancel_export(id);
    app.shell
        .wait_for(|event| matches!(event, AppEvent::ExportFinished(_)));
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
    let folder = std::fs::read_dir(clip.parent().expect("folder")).expect("folder");
    assert_eq!(folder.count(), 1);
}

fn asked_to_let_go(event: &AppEvent) -> bool {
    matches!(event, AppEvent::ExportReplaces(_))
}

fn ended(app: &TestApp) -> ExportFinished {
    let ended = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
    app.shell.wait_for(ended);
    let events = app.shell.events().into_iter();
    let mut ended = events.filter_map(|event| match event {
        AppEvent::ExportFinished(finished) => Some(finished),
        _ => None,
    });
    ended.next().expect("finished")
}

#[test]
fn a_clip_is_replaced_once_whoever_plays_it_lets_go() {
    let (app, clip, before) = with_a_clip("replace-let-go");
    let playing = hold(&clip);
    app.core.start_export(replaces(&clip)).expect("export");
    app.shell.wait_for(asked_to_let_go);
    std::thread::sleep(NEXT_TRY * 2);
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
    drop(playing);
    let finished = ended(&app);
    assert!(finished.replaced, "{:?}", finished.error);
    assert_ne!(std::fs::read(&clip).expect("clip"), before);
}

#[test]
fn a_library_that_fails_says_its_own_reason() {
    let (app, clip, before) = with_a_clip("replace-library");
    let playing = hold(&clip);
    app.core.start_export(replaces(&clip)).expect("export");
    app.shell.wait_for(asked_to_let_go);
    app.break_library();
    drop(playing);
    let error = ended(&app).error.expect("refused");
    assert_eq!(error.code, "library_failed");
    assert!(
        error.params["detail"]
            .as_str()
            .expect("why")
            .contains("clips")
    );
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
}

#[test]
fn an_extract_with_a_part_missing_does_not_replace_its_clip() {
    let (app, clip, before) = with_a_clip("replace-incomplete");
    app.shell.clear();
    let longer = ExportInput {
        end_secs: 30.0,
        ..replaces(&clip)
    };
    app.core.start_export(longer).expect("export");
    let finished = ended(&app);
    assert_eq!(code(&finished), "replace_incomplete");
    assert_eq!(finished.warnings[0].code, "export_shorter");
    let extract = clip.with_file_name("clip_extrait.mp4");
    assert_eq!(finished.path, Some(text(&extract)));
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
    assert!(!app.shell.events().iter().any(asked_to_let_go));
}

#[test]
fn an_export_that_fails_never_touches_the_clip_it_would_replace() {
    let (app, clip, before) = with_a_clip("replace-failed");
    app.shell.clear();
    let backwards = ExportInput {
        start_secs: 50.0,
        end_secs: 40.0,
        ..replaces(&clip)
    };
    app.core.start_export(backwards).expect("export");
    assert!(ended(&app).failure().is_some());
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
    assert!(!app.shell.events().iter().any(asked_to_let_go));
}

#[test]
fn a_compression_that_failed_is_not_tried_again_on_the_extract() {
    let (app, clip, _) = with_a_clip("replace-retry");
    let error = Localized::new("over_target");
    app.held_job(&text(&clip), JobState::Failed { error });
    app.held_job(&text(&clip), JobState::Cancelled);
    app.held_job("another.mp4", JobState::Cancelled);
    assert!(export(&app, &clip).replaced);
    let left = app.core.compress_jobs();
    let left: Vec<_> = left.iter().map(|job| job.source.as_str()).collect();
    assert_eq!(left, ["another.mp4"]);
}

#[test]
fn a_file_already_named_like_the_original_is_never_overwritten() {
    let (app, clip, _) = with_a_clip("replace-name-taken");
    let other = clip.with_file_name("clip_original.mp4");
    std::fs::write(&other, b"another original").expect("other");
    assert!(export(&app, &clip).replaced);
    assert_eq!(std::fs::read(&other).expect("other"), b"another original");
    let recycled = app.shell.recycled();
    assert_eq!(recycled.len(), 1);
    assert_ne!(recycled[0], other);
}

#[test]
fn an_original_left_aside_is_named_and_listed_beside_its_extract() {
    let (app, clip, before) = with_a_clip("replace-aside");
    app.shell.hold_when_recycled(&clip);
    app.held_job(&text(&clip), JobState::Cancelled);
    let finished = export(&app, &clip);
    assert_eq!(code(&finished), "replace_original_aside");
    assert!(app.core.compress_jobs().is_empty());
    assert!(finished.replaced && finished.path == Some(text(&clip)));
    let aside = clip.with_file_name("clip_original.mp4");
    assert_eq!(std::fs::read(&aside).expect("original"), before);
    assert_ne!(std::fs::read(&clip).expect("extract"), before);
    for listed in [&aside, &clip] {
        assert!(app.core.get_clip(&text(listed)).is_ok(), "{listed:?}");
    }
}

#[test]
fn an_extract_that_goes_away_meanwhile_replaces_nothing() {
    let (app, clip, before) = with_a_clip("replace-extract-gone");
    let playing = hold(&clip);
    app.core.start_export(replaces(&clip)).expect("export");
    app.shell.wait_for(asked_to_let_go);
    std::fs::remove_file(clip.with_file_name("clip_extrait.mp4")).expect("removed");
    drop(playing);
    let finished = ended(&app);
    assert_eq!(code(&finished), "replace_extract_gone");
    assert!(!finished.replaced && finished.path.is_none());
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
}

#[test]
fn a_cancelled_extract_that_something_reads_for_a_moment_does_not_stay() {
    let (app, clip, before) = with_a_clip("replace-cancelled-read");
    let playing = hold(&clip);
    let id = app.core.start_export(replaces(&clip)).expect("export");
    app.shell.wait_for(asked_to_let_go);
    let extract = clip.with_file_name("clip_extrait.mp4");
    let reading = hold(&extract);
    app.core.cancel_export(id);
    std::thread::sleep(NEXT_TRY * 3);
    assert!(extract.exists());
    // Only the extract reader leaves. A pending replacement must still find the
    // original busy until the worker has acknowledged cancellation.
    drop(reading);
    let finished = ended(&app);
    drop(playing);
    assert!(finished.was_cancelled(), "{:?}", finished.error);
    assert!(!extract.exists());
    assert_eq!(std::fs::read(&clip).expect("original"), before);
}

#[test]
fn the_quota_waits_for_the_end_of_a_replacement() {
    let (app, clip, _) = with_a_clip("replace-quota");
    app.start_engine();
    app.stop_watching();
    app.core
        .set_config(serde_json::json!({ "storage": { "quota_gb": 1 } }))
        .expect("quota");
    let playing = hold(&clip);
    app.core.start_export(replaces(&clip)).expect("export");
    app.shell.wait_for(asked_to_let_go);
    let large = app.large_clip("large", 2_000_000_000);
    app.core.library_changed(std::slice::from_ref(&large));
    assert!(large.exists(), "both files of the replacement still count");
    drop(playing);
    assert!(ended(&app).replaced);
    assert!(!large.exists());
}

// The clips are written after the quota is agreed to, and one more extract goes over it.
fn near_the_quota(name: &str, favorite: bool) -> (TestApp, PathBuf, Vec<u8>) {
    let app = TestApp::new(name);
    app.open_library();
    app.start_engine();
    app.stop_watching();
    app.core
        .set_config(serde_json::json!({ "storage": { "quota_gb": 1 } }))
        .expect("quota");
    let clip = app.video_clip("clip");
    let before = std::fs::read(&clip).expect("clip");
    let large = app.large_clip("large", 1_000_000_000 - before.len() as u64 - 1000);
    std::thread::sleep(NEXT_TRY);
    for path in [&clip, &large] {
        let file = std::fs::File::options().write(true).open(path);
        file.and_then(|file| file.set_modified(std::time::SystemTime::now()))
            .expect("date");
    }
    app.core.library_changed(&[clip.clone(), large.clone()]);
    app.core
        .set_clip_favorite(&text(&large), true)
        .expect("favorite");
    app.core
        .set_clip_favorite(&text(&clip), favorite)
        .expect("favorite");
    (app, clip, before)
}

#[test]
fn the_quota_never_takes_the_original_of_a_replacement_that_failed() {
    for favorite in [false, true] {
        for cause in ["refused", "aside", "incomplete"] {
            let name = format!("replace-quota-{cause}-{favorite}");
            let (app, clip, before) = near_the_quota(&name, favorite);
            match cause {
                "refused" => app.shell.refuse_recycle(),
                "aside" => app.shell.hold_when_recycled(&clip),
                _ => {}
            }
            let end_secs = if cause == "incomplete" { 30.0 } else { 0.5 };
            let input = ExportInput {
                end_secs,
                ..replaces(&clip)
            };
            app.core.start_export(input).expect("export");
            let finished = ended(&app);
            assert!(finished.failure().is_some(), "{name}");
            let original = match cause {
                "aside" => clip.with_file_name("clip_original.mp4"),
                _ => clip.clone(),
            };
            app.shell.let_go();
            app.core.library_changed(std::slice::from_ref(&original));
            let extract = finished.path.expect("extract");
            assert!(Path::new(&extract).exists(), "{name}");
            let kept = std::fs::read(&original).ok();
            assert!(kept.as_ref() == Some(&before), "{name}");
            let listed = app.core.get_clip(&text(&original)).expect("listed");
            assert_eq!(listed.favorite, favorite, "{name}");
        }
    }
}

#[test]
fn an_original_that_may_not_be_in_the_recycle_bin_is_said() {
    let (app, clip, before) = with_a_clip("replace-maybe-lost");
    app.shell.lose_when_recycled();
    let finished = export(&app, &clip);
    assert_eq!(code(&finished), "replace_maybe_lost");
    assert!(finished.replaced && finished.path == Some(text(&clip)));
    let warning = finished.error.as_ref().expect("recycle warning");
    assert_eq!(
        crate::view::alerts::message(crate::i18n::Language::ZhCn, warning),
        "原文件已被替换，但 Windows 报告了错误。旧文件可能未移到回收站。"
    );
    assert_ne!(std::fs::read(&clip).expect("extract"), before);
}

#[test]
fn the_mix_of_a_clip_stays_only_when_the_extract_has_the_same_tracks() {
    for (tracks, mix, stays) in [
        (vec![0], false, true),
        (vec![0], true, false),
        (Vec::new(), false, false),
    ] {
        let app = TestApp::new(&format!("replace-mix-{mix}-{stays}"));
        let clip = app.video_clip_with_sound("clip");
        app.open_library();
        let half = crate::clips::TrackMix {
            volume: 0.5,
            ..crate::view::mix::FULL_VOLUME
        };
        let chosen = crate::clips::ClipMix {
            tracks: vec![half],
            full_mix_chosen: false,
        };
        app.core.set_clip_mix(&text(&clip), chosen).expect("mix");
        let input = ExportInput {
            gains: vec![0.5; tracks.len()],
            tracks,
            mix,
            ..replaces(&clip)
        };
        app.core.start_export(input).expect("export");
        let finished = ended(&app);
        assert!(finished.replaced, "{:?}", finished.error);
        let left = app.core.clip_mix(&text(&clip)).expect("read");
        assert_eq!(left.is_some(), stays, "mixed: {mix}");
    }
}

#[test]
fn an_extract_that_another_app_reads_is_not_taken_for_the_original() {
    let (app, clip, before) = with_a_clip("replace-extract-held");
    let playing = hold(&clip);
    app.core.start_export(replaces(&clip)).expect("export");
    app.shell.wait_for(asked_to_let_go);
    let extract = clip.with_file_name("clip_extrait.mp4");
    let reading = hold(&extract);
    drop(playing);
    let finished = ended(&app);
    assert_eq!(code(&finished), "replace_extract_in_use");
    assert_eq!(finished.path, Some(text(&extract)));
    assert_eq!(std::fs::read(&clip).expect("clip"), before);
    drop(reading);
}

#[test]
fn a_replacement_without_an_extract_does_not_keep_its_clip_from_the_quota() {
    for cancelled in [true, false] {
        let name = format!("replace-quota-no-extract-{cancelled}");
        let (app, clip, _) = near_the_quota(&name, false);
        let playing = hold(&clip);
        let start_secs = if cancelled { 0.0 } else { 50.0 };
        let input = ExportInput {
            start_secs,
            ..replaces(&clip)
        };
        let id = app.core.start_export(input).expect("export");
        if cancelled {
            app.shell.wait_for(asked_to_let_go);
            app.core.cancel_export(id);
        }
        let finished = ended(&app);
        assert!(finished.error.is_some() && finished.path.is_none());
        assert_eq!(finished.was_cancelled(), cancelled);
        drop(playing);
        std::thread::sleep(NEXT_TRY);
        let later = app.video_clip("later");
        let file = std::fs::File::options().write(true).open(&later);
        file.and_then(|file| file.set_modified(std::time::SystemTime::now()))
            .expect("date");
        app.core.library_changed(std::slice::from_ref(&later));
        assert!(!clip.exists() && later.exists(), "{name}");
    }
}

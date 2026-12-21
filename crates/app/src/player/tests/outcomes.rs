use std::path::Path;

use palaclips_app_core::i18n::Language;

use super::*;

fn listed(app: &TestApp, path: &Path) -> ClipToPlay {
    ClipToPlay::read(&app.core, &path.to_string_lossy(), false).expect("clip")
}

fn kept_volume(app: &TestApp, path: &str) -> Option<f32> {
    let mix = app.core.clip_mix(path).expect("mix")?;
    mix.tracks.first().map(|track| track.volume)
}

#[test]
fn an_export_leaves_out_the_full_mix_only_when_someone_muted_it() {
    let app = TestApp::new("player-export-tracks");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let shown = opened.player_shown();
    let exported = || {
        let rows = shown.get_tracks();
        let rows: Vec<bool> = rows.iter().map(|track| track.exported).collect();
        let mut asked = None;
        opened.player().change(|opened| {
            asked = opened.export(Language::Fr).map(|request| request.tracks);
            opened.export = Export::default();
        });
        (rows, asked)
    };
    shown.invoke_set_volume(1, 50.0);
    assert_eq!(player.told().gains, [0.0, 0.5, 1.0, 1.0]);
    assert_eq!(exported(), (vec![true; 4], Some(vec![0, 1, 2, 3])));
    shown.invoke_mute(0);
    shown.invoke_mute(0);
    let without = vec![false, true, true, true];
    assert_eq!(exported(), (without, Some(vec![1, 2, 3])));
}

#[test]
fn the_mix_of_a_clip_is_written_however_the_clip_is_left() {
    let app = TestApp::new("player-mix-kept");
    let path = app.clip("mix");
    let name = path.to_string_lossy().into_owned();
    app.open_library();
    let opened = OnScreen::at(&app, Place::Gallery);
    let page = opened.player();
    let change = |volume: f32| {
        opened.page.clip_found(Ok(listed(&app, &path)));
        opened.settle();
        opened.player_shown().invoke_set_volume(0, volume);
    };
    change(50.0);
    opened.screen.after(500);
    wait_until(|| kept_volume(&app, &name) == Some(0.5));
    opened.player_shown().invoke_set_volume(0, 40.0);
    page.close();
    wait_until(|| kept_volume(&app, &name) == Some(0.4));
    change(30.0);
    page.close_with_the_window();
    assert_eq!(kept_volume(&app, &name), Some(0.3));
}

#[test]
fn the_export_button_writes_one_file_with_the_chosen_name() {
    let app = TestApp::new("player-export-file");
    let path = app.video_clip("clip");
    app.open_library();
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.page.clip_found(Ok(listed(&app, &path)));
    opened.settle();
    let shown = opened.player_shown();
    shown.set_extract_name("  ".into());
    shown.invoke_name_edited();
    shown.invoke_export();
    assert!(!shown.get_exporting(), "a file needs a name");
    shown.set_extract_name("mine".into());
    shown.invoke_name_edited();
    shown.invoke_export();
    shown.invoke_export();
    assert!(shown.get_exporting());
    let ended = |event: &AppEvent| matches!(event, AppEvent::ExportFinished(_));
    app.shell.wait_for(ended);
    assert!(path.with_file_name("mine.mp4").exists());
    assert!(!path.with_file_name("mine_2.mp4").exists());
    assert_eq!(
        app.shell
            .events()
            .iter()
            .filter(|event| ended(event))
            .count(),
        1
    );
}

#[test]
fn leaving_the_page_stops_the_clip() {
    let app = TestApp::new("player-left");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    opened.press(" ");
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    assert!(!opened.player_shown().get_open());
    wait_until(|| Arc::strong_count(&player.0) == 1);
}

#[test]
fn a_clip_asked_for_before_changing_page_does_not_open() {
    let app = TestApp::new("player-asked");
    let opened = OnScreen::at(&app, Place::Gallery);
    let found = |clip| {
        let (mix, plays) = (None, true);
        Ok(ClipToPlay { clip, mix, plays })
    };
    let first = opened.page.next_asked();
    let second = opened.page.next_asked();
    opened.page.clip_answered(first, found(clip()));
    assert!(!opened.player().is_open(), "another clip was asked for");
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.page.clip_answered(second, found(clip()));
    assert!(!opened.player().is_open());
    let last = opened.page.next_asked();
    opened.page.clip_answered(last, found(clip()));
    assert!(opened.player().is_open());
}

#[test]
fn a_clip_opened_over_another_one_keeps_the_place_of_the_video() {
    let app = TestApp::new("player-replaced");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let place = opened.player().area.get();
    assert!(!place.is_empty());
    let mut other = clip();
    other.path = "C:\\Clips\\other.mp4".into();
    opened.play(other);
    assert!(!opened.player().area.get().is_empty());
}

#[test]
fn an_answer_about_a_closed_clip_does_not_reach_the_next_one() {
    let app = TestApp::new("player-late-answer");
    let opened = OnScreen::at(&app, Place::Gallery);
    let page = opened.player();
    let id = || page.opened.borrow().as_ref().map(|opened| opened.id);
    opened.play(clip());
    let before = id().expect("clip");
    page.close();
    opened.play(clip());
    assert_ne!(id(), Some(before));
    let refused: Result<(), _> = Err(Localized::new("clip_unknown"));
    page.answered(before, refused, |_, _, _| panic!("another clip"));
}

#[test]
fn an_error_of_another_page_is_said_in_the_player_in_front() {
    let app = TestApp::new("player-other-error");
    let opened = OnScreen::at(&app, Place::Gallery);
    let gallery = Gallery::get(opened.page.ui());
    opened.play(clip());
    crate::window::tell(vec![Localized::new("disk_full")]);
    assert_ne!(opened.player_shown().get_error(), "");
    assert_eq!(gallery.get_error(), "");
    opened.player_shown().invoke_back();
    crate::window::tell(vec![Localized::new("disk_full")]);
    assert_ne!(gallery.get_error(), "");
}

#[test]
fn trying_again_forgets_what_went_wrong_before() {
    let app = TestApp::new("player-retry");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let page = opened.player();
    page.event(Event::Audible(false));
    page.event(Event::TrackTooLate { track: 1 });
    page.event(Event::Failed(EngineError::PlaybackStopped("son")));
    opened.player_shown().invoke_retry();
    let shown = opened.player_shown();
    assert_eq!(shown.get_troubles().row_count(), 0);
    assert!(shown.get_tracks().iter().all(|track| !track.warns));
}

#[test]
fn a_failure_of_another_export_is_given_back_once_the_number_is_known() {
    let mut export = Export::started();
    export.ended = vec![
        finished(3, None, Some("disk_full")),
        finished(4, None, Some("export_cancelled")),
    ];
    let codes: Vec<_> = export.numbered(5).iter().map(|error| error.code).collect();
    assert_eq!(codes, ["disk_full"]);
    assert!(export.running);
}

#[test]
fn a_click_and_a_drag_on_the_time_bar_move_the_clip() {
    let app = TestApp::new("player-scrub");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let shown = opened.player_shown();
    shown.invoke_scrub_start(50.0, 100.0);
    shown.invoke_scrub_end();
    opened.player().event(Event::Shown { at_secs: 30.0 });
    assert_eq!(player.at(), (30.0, false));
    shown.invoke_scrub_start(10.0, 100.0);
    shown.invoke_scrub_move(75.0, 100.0);
    assert_eq!(shown.get_time(), "00:45.00");
    shown.invoke_scrub_end();
    opened.player().event(Event::Shown { at_secs: 45.0 });
    assert_eq!(player.at(), (45.0, false));
}

#[test]
fn a_mix_refused_while_the_window_closes_is_announced() {
    let app = TestApp::new("player-mix-refused");
    app.open_library();
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    opened.player_shown().invoke_set_volume(1, 50.0);
    opened.player().close_with_the_window();
    assert_eq!(app.shell.toasts().len(), 1);
    let alerts = app.core.status().expect("status").alerts;
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].text.code, "clip_failed");
    assert_eq!(alerts[0].text.params["reason"]["code"], "clip_unknown");
}

#[test]
fn the_star_and_the_end_of_the_cut_chosen_in_the_player_are_kept() {
    let app = TestApp::new("player-star-kept");
    let path = app.clip("star");
    let name = path.to_string_lossy().into_owned();
    app.open_library();
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.page.clip_found(Ok(listed(&app, &path)));
    opened.settle();
    let shown = opened.player_shown();
    let starred = || app.core.get_clip(&name).expect("clip").favorite;
    shown.invoke_toggle_favorite();
    opened.work_done();
    assert!(starred());
    shown.invoke_toggle_favorite();
    opened.work_done();
    assert!(!starred(), "the page knows the clip is a favorite now");
    shown.invoke_pick_cut_end(2);
    opened.work_done();
    assert_eq!(app.core.player().at_cut_end, AtCutEnd::Repeat);
    assert_eq!(shown.get_at_cut_end(), 2);
}

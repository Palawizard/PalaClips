use super::super::state::{CopyOf, keep_error};
use super::*;

#[test]
fn the_end_of_the_file_does_what_was_chosen_when_the_cut_reaches_it() {
    let app = TestApp::new("player-file-end");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let page = opened.player();
    for (end, choice, playing, position) in [
        (LENGTH, AtCutEnd::Continue, true, 59.9),
        (LENGTH, AtCutEnd::Stop, false, LENGTH),
        (LENGTH, AtCutEnd::Repeat, true, 10.0),
        (30.0, AtCutEnd::Stop, true, 59.9),
        (30.0, AtCutEnd::Repeat, true, 59.9),
    ] {
        let kept = app
            .core
            .update(|settings| settings.player.at_cut_end = choice);
        kept.expect("settings");
        page.change(|opened| {
            opened.move_edge(CutEdge::End, LENGTH);
            opened.move_edge(CutEdge::Start, 10.0);
            opened.move_edge(CutEdge::End, end);
            opened.seek(59.9);
            opened.media.play();
        });
        page.event(Event::Ended { incomplete: false });
        assert_eq!(player.at(), (position, playing), "{choice:?} {end}");
    }
    let troubles = || opened.player_shown().get_troubles().row_count();
    assert_eq!(troubles(), 0);
    page.event(Event::Ended { incomplete: true });
    assert_eq!(troubles(), 1, "a clip cut short says so");
}

#[test]
fn an_action_that_succeeds_leaves_the_error_of_another_one() {
    let app = TestApp::new("player-kept-error");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let (page, shown) = (opened.player(), opened.player_shown());
    let id = page.opened.borrow().as_ref().expect("clip").id;
    let refused: Result<(), _> = Err(Localized::new("disk_full"));
    page.answered(id, refused, |_, opened, answer| {
        keep_error(&mut opened.error, answer);
    });
    assert_ne!(shown.get_error(), "");
    page.answered(id, Ok(()), |_, opened, answer| {
        keep_error(&mut opened.error, answer);
    });
    assert_ne!(shown.get_error(), "", "still said");

    page.change(|opened| opened.export.error = Some(Localized::new("export_too_short")));
    page.answered(id, Ok(()), |page, opened, copied| {
        page.show_copied(opened, CopyOf::Export, copied);
    });
    assert!(shown.get_copied());
    assert_ne!(shown.get_export_error(), "", "still said");
    opened.screen.after(7000);
    assert!(!shown.get_copied());
    page.answered(id, Ok(()), |page, opened, copied| {
        page.show_copied(opened, CopyOf::Clip, copied);
    });
    assert_ne!(shown.get_notice(), "");
    let refused: Result<(), _> = Err(Localized::new("clip_unknown"));
    page.answered(id, refused, |page, opened, copied| {
        page.show_copied(opened, CopyOf::Clip, copied);
    });
    assert_eq!(shown.get_notice(), "");
}

#[test]
fn a_failure_with_no_page_to_say_it_waits_on_the_status_page() {
    let app = TestApp::new("player-failure-elsewhere");
    let opened = OnScreen::at(&app, Place::Capture);
    let kept = || {
        let alerts = app.core.status().expect("status").alerts;
        let codes = alerts.iter().map(|alert| alert.text.code);
        codes.collect::<Vec<_>>()
    };
    let refused = finished(4, None, Some("disk_full"));
    opened.page.receive(AppEvent::ExportFinished(refused));
    assert_eq!(kept(), ["disk_full"]);
    assert!(app.shell.toasts().is_empty(), "the window is open");
    let cancelled = finished(5, None, Some("export_cancelled"));
    opened.page.receive(AppEvent::ExportFinished(cancelled));
    assert_eq!(kept().len(), 1);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.settle();
    crate::window::tell(vec![Localized::new("clip_unknown")]);
    let status = crate::ui::Status::get(opened.page.ui());
    assert_ne!(status.get_notice(), "");
    assert_eq!(
        kept(),
        ["disk_full", "clip_unknown"],
        "the notice goes away"
    );
}

#[test]
fn a_track_that_can_not_be_read_says_so_and_the_export_follows_the_mix_again() {
    let app = TestApp::new("player-unreadable-track");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let (page, shown) = (opened.player(), opened.player_shown());
    page.event(Event::Opened {
        duration_secs: LENGTH,
        readable_tracks: vec![true, false, true, true],
    });
    let tracks = || shown.get_tracks().iter().collect::<Vec<_>>();
    let warns: Vec<bool> = tracks().iter().map(|track| track.warns).collect();
    assert_eq!(warns, [false, true, false, false]);
    assert_ne!(tracks()[1].message, "");
    let exported = || {
        let tracks = tracks();
        tracks
            .iter()
            .map(|track| track.exported)
            .collect::<Vec<_>>()
    };
    let before = exported();
    shown.invoke_toggle_exported(2);
    assert!(!shown.get_follows_mix());
    assert_ne!(exported(), before);
    assert_eq!(exported()[2], !before[2]);
    shown.invoke_follow_mix();
    assert!(shown.get_follows_mix());
    assert_eq!(exported(), before);
}

#[test]
fn an_export_is_cancelled_whether_its_number_is_known_or_not_yet() {
    use std::sync::atomic::Ordering;
    let app = TestApp::new("player-export-cancel");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let (page, shown) = (opened.player(), opened.player_shown());
    let id = page.opened.borrow().as_ref().expect("clip").id;
    let stopped = [7, 8].map(|id| app.running_export(id));
    let stopped = || [0, 1].map(|index| stopped[index].load(Ordering::Relaxed));

    page.change(|opened| opened.export = Export::started());
    shown.invoke_cancel_export();
    assert_eq!(stopped(), [false, false], "nothing to stop yet");
    assert!(shown.get_exporting());
    page.answered(id, Ok(7), |page, opened, started| {
        page.export_started(opened, started);
    });
    assert_eq!(stopped(), [true, false]);
    page.export_finished(finished(7, None, Some("export_cancelled")));
    assert!(!shown.get_exporting());
    assert_eq!(shown.get_export_error(), "");

    page.change(|opened| opened.export = Export::started());
    page.answered(id, Ok(8), |page, opened, started| {
        page.export_started(opened, started);
    });
    assert_eq!(stopped(), [true, false]);
    shown.invoke_cancel_export();
    assert_eq!(stopped(), [true, true]);

    page.change(|opened| opened.export = Export::started());
    let refused = Err(Localized::new("disk_full"));
    page.answered(id, refused, |page, opened, started| {
        page.export_started(opened, started);
    });
    assert!(!shown.get_exporting());
    assert_ne!(shown.get_export_error(), "");
}

#[test]
fn an_export_that_does_not_start_still_tells_how_the_one_of_another_clip_ended() {
    let app = TestApp::new("player-export-refused-others");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let page = opened.player();
    let id = page.opened.borrow().as_ref().expect("clip").id;
    page.change(|opened| opened.export = Export::started());
    assert!(
        page.export_finished(finished(3, None, Some("disk_full")))
            .is_empty()
    );
    let refused = Err(Localized::new("file_missing"));
    page.answered(id, refused, |page, opened, started| {
        page.export_started(opened, started);
    });
    let told = || {
        let opened = page.opened.borrow();
        let opened = opened.as_ref().expect("clip");
        [&opened.export.error, &opened.error].map(|error| error.as_ref().map(|error| error.code))
    };
    assert_eq!(told(), [Some("file_missing"), None::<&str>]);
    crate::testing::main_thread::run();
    assert_eq!(told(), [Some("file_missing"), Some("disk_full")]);
}

#[test]
fn a_player_starts_where_the_clip_was_with_its_mix_and_plays_only_when_asked() {
    let app = TestApp::new("player-start");
    let opened = OnScreen::at(&app, Place::Gallery);
    let page = opened.player();
    for plays in [true, false] {
        opened.page.clip_found(Ok(ClipToPlay {
            clip: clip(),
            mix: None,
            plays,
        }));
        let player = FakePlayer::default();
        page.change(|opened| page.started(opened, Ok((None, Box::new(player.clone())))));
        assert_eq!(player.told().playing, plays);
        page.change(|opened| assert!(!opened.plays, "asked once"));
        page.close();
    }

    opened.page.clip_found(Ok(ClipToPlay {
        clip: clip(),
        mix: None,
        plays: true,
    }));
    opened.player_shown().invoke_set_volume(1, 50.0);
    opened.player_shown().invoke_mute(2);
    page.change(|opened| {
        opened.seek(12.0);
        let (gains, from) = page.first_sound(opened);
        assert_eq!(
            gains,
            [0.0, 0.5, 0.0, 1.0],
            "the full mix is muted by default"
        );
        assert_eq!(from, 12.0);
    });
    let lost = EngineError::PlaybackScreenLost("screen".into());
    page.change(|opened| page.started(opened, Err(lost)));
    opened.settle();
    assert_ne!(opened.player_shown().get_failure(), "");
    assert_eq!(opened.player_shown().get_time(), "00:12.00");
}

struct Stuck(std::sync::mpsc::Receiver<()>);

impl Playback for Stuck {
    fn play(&self) {}
    fn pause(&self) {}
    fn seek(&self, _: f64) {}
    fn set_gains(&self, _: &[f32]) {}
    fn redraw(&self) {}
    fn playing(&self) -> bool {
        false
    }
    fn position(&self) -> f64 {
        0.0
    }
}

impl Drop for Stuck {
    fn drop(&mut self) {
        self.0.recv().ok();
    }
}

#[test]
fn a_player_that_does_not_end_does_not_hold_the_window_that_closes() {
    let app = TestApp::new("player-stuck");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let (release, held) = std::sync::mpsc::channel();
    opened.player().change(|opened| drop(opened.media.stop()));
    opened
        .player()
        .change(|opened| opened.media.start(Box::new(Stuck(held))));
    let before = Instant::now();
    opened.player().close_with_the_window();
    let waited = before.elapsed().as_millis();
    assert!((400..3000).contains(&waited), "{waited} ms");
    assert!(opened.player().opened.borrow().is_none());
    release.send(()).expect("the player still ends on its own");
}

#[test]
fn the_warnings_of_one_export_do_not_write_over_each_other() {
    let app = TestApp::new("player-two-warnings");
    let opened = OnScreen::at(&app, Place::Gallery);
    let gallery = Gallery::get(opened.page.ui());
    let warned = ExportFinished {
        warnings: vec![
            Localized::new("export_starts_late").with("seconds", 1.5),
            Localized::new("export_shorter").with("seconds", 2),
        ],
        ..finished(4, Some("C:/a/x.mp4"), None)
    };
    opened.page.receive(AppEvent::ExportFinished(warned));
    opened.settle();
    let alerts = app.core.status().expect("status").alerts;
    let kept: Vec<&str> = alerts.iter().map(|alert| alert.text.code).collect();
    assert_eq!(kept, ["export_shorter"]);
    let said = gallery.get_error();
    assert!(said.contains("1,5"), "the first one is on the page: {said}");
}

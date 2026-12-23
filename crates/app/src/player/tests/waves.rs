use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::super::state::Wave;
use super::*;
use crate::testing::main_thread;

type Leaving = (&'static str, fn(&OnScreen));

impl OnScreen {
    fn waves_read(&self) {
        for _ in 0..4 {
            if let Some(reading) = &*self.player().reading.borrow() {
                assert!(reading.worker.wait(Duration::from_secs(20)));
            }
            main_thread::run();
        }
        self.settle();
    }

    fn wave_widths(&self) -> Vec<Option<u32>> {
        let opened = self.player().opened.borrow();
        let waves = opened.as_ref().expect("clip").waves.iter();
        let width = |wave: &Wave| match wave {
            Wave::Waiting | Wave::Missing => None,
            Wave::Read { peaks, picture } => {
                assert!(!peaks.is_empty());
                Some(picture.size().width)
            }
        };
        waves.map(width).collect()
    }
}

#[test]
fn the_sound_of_each_track_is_drawn_and_follows_the_width_it_is_given() {
    let app = TestApp::new("player-waves");
    let path = app.clip("waves");
    app.open_library();
    let clip = app.core.get_clip(&path.to_string_lossy()).expect("clip");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(Clip {
        tracks: vec!["Mix complet".into(), "Micro".into(), "Jeu".into()],
        ..clip
    });
    assert_eq!(opened.wave_widths(), [None; 3]);
    let messages = || {
        let tracks = opened.player_shown().get_tracks();
        tracks.iter().map(|track| track.message).collect::<Vec<_>>()
    };
    assert_eq!(messages(), ["Préparation des pistes…"; 3]);
    opened.waves_read();
    let shown = opened.player_shown();
    assert_eq!(shown.get_waves_error(), "");
    let drawn = opened.wave_widths();
    assert!(drawn[0].is_some(), "the file has one track");
    assert_eq!(drawn[1..], [None; 2], "and nothing for the others");
    let missing = "Cette piste n'est pas dans le fichier";
    assert_eq!(messages(), ["", missing, missing]);
    assert!(!app.dir.join("tracks").exists(), "no track is extracted");
    let beside = std::fs::read_dir(path.parent().expect("dir")).expect("dir");
    assert_eq!(beside.count(), 1, "nothing is written beside the clip");

    let page = opened.player();
    page.wave_read(9, Ok(Some(vec![1, 2])));
    assert_eq!(opened.wave_widths(), drawn, "no such track");
    shown.invoke_waves_sized(drawn[0].expect("width") as f32 / 2.0);
    assert!(opened.wave_widths()[0] < drawn[0]);
}

#[test]
fn sound_that_can_not_be_drawn_says_so_and_is_read_again_when_asked() {
    let app = TestApp::new("player-waves-refused");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let shown = opened.player_shown();
    assert_eq!(shown.get_waves_error(), "");
    opened.waves_read();
    assert_ne!(shown.get_waves_error(), "", "the clip is in no library");
    assert_eq!(opened.wave_widths(), [None; 4]);

    shown.invoke_retry_waves();
    opened.settle();
    assert_eq!(shown.get_waves_error(), "");
    opened.waves_read();
    assert_ne!(shown.get_waves_error(), "");

    shown.invoke_retry_waves();
    opened.settle();
    opened
        .player()
        .wave_read(0, Err(Localized::new("disk_full")));
    opened.settle();
    assert_ne!(shown.get_waves_error(), "", "one track that fails is said");
}

#[test]
fn the_reading_of_the_sound_stops_with_the_clip_it_is_for() {
    let app = TestApp::new("player-waves-stopped");
    let opened = OnScreen::at(&app, Place::Gallery);
    let page = opened.player();
    let reading = || -> Arc<AtomicBool> {
        let reading = page.reading.borrow();
        reading.as_ref().expect("reading").cancel.clone()
    };
    let stopped = |reading: &AtomicBool| reading.load(Ordering::Relaxed);
    let leave: [Leaving; 4] = [
        ("closed", |opened| drop(opened.player().close())),
        ("another clip", |opened| {
            let path = "C:/clips/another.mp4".into();
            opened.play(Clip { path, ..clip() });
        }),
        ("read again", |opened| {
            opened.player_shown().invoke_retry_waves();
        }),
        ("window closed", |opened| {
            opened.player().close_with_the_window();
        }),
    ];
    for (what, leave) in leave {
        opened.play(clip());
        let before = reading();
        assert!(!stopped(&before), "{what}");
        leave(&opened);
        assert!(stopped(&before), "{what}");
        if page.is_open() {
            assert!(!stopped(&reading()), "{what}: the new one goes on");
        }
    }
}

#[test]
fn a_reading_that_was_replaced_says_nothing_any_more() {
    let app = TestApp::new("player-waves-replaced");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let page = opened.player();
    let first = page.reading.take().expect("reading");
    assert!(first.worker.wait(Duration::from_secs(20)));
    first.cancel.store(true, Ordering::Relaxed);
    main_thread::run();
    opened.settle();
    assert_eq!(opened.player_shown().get_waves_error(), "");
}

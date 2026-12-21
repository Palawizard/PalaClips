use std::time::Duration;

use super::super::state::Wave;
use super::*;
use crate::testing::main_thread;

impl OnScreen {
    fn waves_read(&self) {
        for _ in 0..4 {
            if let Some(waves) = &*self.player().waves.borrow() {
                assert!(waves.wait(Duration::from_secs(20)));
            }
            main_thread::run();
        }
        self.settle();
    }

    fn wave_widths(&self) -> Vec<Option<u32>> {
        let opened = self.player().opened.borrow();
        let waves = opened.as_ref().expect("clip").waves.iter();
        let width = |wave: &Wave| match wave {
            Wave::Waiting => None,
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
        tracks: vec!["Mix complet".into(), "Micro".into()],
        ..clip
    });
    assert_eq!(opened.wave_widths(), [None, None]);
    opened.waves_read();
    let shown = opened.player_shown();
    assert_eq!(shown.get_waves_error(), "");
    let drawn = opened.wave_widths();
    assert!(drawn[0].is_some(), "the file has one track");
    assert_eq!(drawn[1], None, "and nothing for the second one");

    let page = opened.player();
    page.wave_read(9, Ok(vec![1, 2]));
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

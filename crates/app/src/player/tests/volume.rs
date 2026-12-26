use palaclips_app_core::settings::Opening;
use slint::platform::PointerEventButton;

use super::*;

fn gains(player: &FakePlayer) -> Vec<f32> {
    player.told().gains.clone()
}

#[test]
fn the_overall_volume_is_heard_and_kept_from_one_clip_to_the_next() {
    let app = TestApp::new("player-overall-volume");
    let opened = OnScreen::at(&app, Place::Gallery);
    let shown = opened.player_shown();
    let player = opened.play(clip());
    assert_eq!(shown.get_overall_volume(), 100.0);
    shown.invoke_set_volume(1, 50.0);
    shown.invoke_set_overall_volume(50.0);
    assert_eq!(gains(&player), [0.0, 0.25, 0.5, 0.5]);
    assert_eq!(app.core.player().volume, 100, "not for every step");
    opened.screen.pass(500);
    opened.work_done();
    assert_eq!(app.core.player().volume, 50);

    opened.player().close();
    opened.play(clip());
    assert_eq!(shown.get_overall_volume(), 50.0);
    let page = opened.player();
    page.change(|opened| {
        let (gains, _) = page.first_sound(opened);
        assert_eq!(gains, [0.0, 0.5, 0.5, 0.5]);
        let export = opened.export(i18n::Language::Fr, false).expect("export");
        assert!(
            export.gains.iter().all(|gain| *gain == 1.0),
            "left as it is"
        );
    });
}

#[test]
fn a_volume_picked_just_before_the_window_closes_is_kept() {
    let app = TestApp::new("player-volume-closing");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    opened.player_shown().invoke_set_overall_volume(30.0);
    opened.player().close_with_the_window();
    assert_eq!(app.core.player().volume, 30);
}

#[test]
fn the_keys_change_the_sound_without_a_control_in_hand() {
    let app = TestApp::new("player-volume-keys");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let shown = opened.player_shown();
    opened.press("m");
    assert_eq!(gains(&player), [0.0; 4]);
    assert!(shown.get_muted() && shown.get_silent());
    assert_eq!(shown.get_mute_label(), "Remettre le son");
    opened.press("m");
    assert_eq!(gains(&player), [0.0, 1.0, 1.0, 1.0]);
    opened.press("m");
    opened.press(Key::DownArrow);
    assert_eq!(shown.get_overall_volume(), 95.0);
    assert!(
        !shown.get_muted(),
        "someone who picks a volume wants to hear it"
    );
    opened.press(Key::UpArrow);
    opened.press(Key::UpArrow);
    assert_eq!(shown.get_overall_volume(), 100.0);
}

#[test]
fn a_full_mix_that_is_exported_without_being_heard_says_so() {
    let app = TestApp::new("player-mix-aside");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let shown = opened.player_shown();
    let asides = || -> Vec<bool> {
        let tracks = shown.get_tracks();
        tracks.iter().map(|track| !track.aside.is_empty()).collect()
    };
    assert_eq!(asides(), [true, false, false, false]);
    shown.invoke_mute(0);
    assert_eq!(asides(), [false; 4], "it is heard");
    shown.invoke_mute(0);
    assert_eq!(asides(), [false; 4], "it is neither heard nor exported");
}

#[test]
fn a_clip_opens_with_what_the_setting_says() {
    let app = TestApp::new("player-opening");
    let opened = OnScreen::at(&app, Place::Gallery);
    for (opening, heard) in [
        (Opening::Separate, [0.0, 1.0, 1.0, 1.0]),
        (Opening::FullMix, [1.0, 0.0, 0.0, 0.0]),
        (Opening::Everything, [1.0; 4]),
    ] {
        app.core
            .update(|settings| settings.player.open_with(opening))
            .expect("saved");
        opened.play(clip());
        let page = opened.player();
        page.change(|opened| assert_eq!(page.first_sound(opened).0, heard, "{opening:?}"));
        page.close();
    }
}

#[test]
fn a_slider_in_the_hand_of_the_keyboard_leaves_the_clip_alone() {
    let app = TestApp::new("player-slider-keys");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let shown = opened.player_shown();
    let cut = || (shown.get_cut_start(), shown.get_cut_end());
    let whole = cut();
    player.reaches(20.0);
    for name in ["Volume général", "Volume de Micro", "Début de la découpe"] {
        let slider = opened.item(AccessibleRole::Slider, name);
        for key in [" ", ",", ".", "i", "o"] {
            assert!(ask_focus(opened.window(), &slider), "{name}");
            opened.press(key);
            assert_eq!(player.at(), (20.0, false), "{name} {key:?}");
            assert_eq!(cut(), whole, "{name} {key:?}");
        }
    }
    let slider = opened.item(AccessibleRole::Slider, "Volume général");
    opened.click(inside(&slider, 0.5, 0.5), PointerEventButton::Left);
    opened.press(" ");
    assert!(player.playing(), "the mouse only took it for a moment");
}

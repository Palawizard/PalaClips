use slint::LogicalPosition;
use slint::platform::WindowEvent;

use super::*;
use crate::testing::is_enabled;

const TIME_BAR: &str = "Position de lecture";

impl OnScreen {
    pub fn zoom(&self) -> Zoom {
        let opened = self.player().opened.borrow();
        opened.as_ref().expect("clip").zoom
    }

    fn look_at(&self, zoom: Zoom) {
        self.player().change(|opened| opened.zoom = zoom);
        self.settle();
    }

    fn turn_the_wheel(&self, (x, y): (f32, f32), held: Option<Key>, delta_y: f32) {
        let position = LogicalPosition::new(x, y);
        let text = held.map(slint::SharedString::from);
        self.screen.send(WindowEvent::PointerMoved { position });
        if let Some(text) = text.clone() {
            self.screen.send(WindowEvent::KeyPressed { text });
        }
        self.screen.send(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        });
        if let Some(text) = text {
            self.screen.send(WindowEvent::KeyReleased { text });
        }
        self.settle();
    }
}

fn seen(zoom: Zoom) -> (f64, f64) {
    (zoom.from(), zoom.from() + zoom.span())
}

#[test]
fn the_buttons_zoom_around_the_playhead() {
    let app = TestApp::new("player-zoom-buttons");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let enabled = |name: &str| is_enabled(&opened.item(AccessibleRole::Button, name));
    assert!(enabled("Zoom avant") && !enabled("Zoom arrière"));
    player.reaches(45.0);
    opened.click_on(AccessibleRole::Button, "Zoom avant");
    opened.settle();
    assert_eq!(seen(opened.zoom()), (22.5, 52.5));
    let played = opened.player_shown().get_played();
    assert!((played - 0.75).abs() < 0.002, "{played}");
    assert!(enabled("Zoom avant") && enabled("Zoom arrière"));
    player.reaches(5.0);
    opened.click_on(AccessibleRole::Button, "Zoom avant");
    assert_eq!(seen(opened.zoom()), (30.0, 45.0), "around the middle");
    for _ in 0..5 {
        opened.click_on(AccessibleRole::Button, "Zoom avant");
    }
    assert_eq!(opened.zoom().span(), 1.0);
    assert!(!enabled("Zoom avant"));
    for _ in 0..7 {
        opened.click_on(AccessibleRole::Button, "Zoom arrière");
    }
    assert_eq!(opened.zoom(), Zoom::whole(LENGTH));
}

#[test]
fn the_wheel_zooms_under_the_pointer_on_the_bar_and_on_the_waves() {
    let app = TestApp::new("player-zoom-wheel");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let whole = Zoom::whole(LENGTH);
    let on_the_bar = inside(&opened.item(AccessibleRole::Slider, TIME_BAR), 0.25, 0.5);
    let lane = opened.item(AccessibleRole::Groupbox, "Mix complet");
    let on_a_wave = (on_the_bar.0, inside(&lane, 0.0, 0.5).1);
    for (place, held) in [(on_the_bar, None), (on_a_wave, Some(Key::Control))] {
        opened.look_at(whole);
        opened.turn_the_wheel(place, held, 120.0);
        let (from, to) = seen(opened.zoom());
        assert!(
            (from - 7.5).abs() < 0.1 && (to - 37.5).abs() < 0.1,
            "{held:?}: {from} to {to}"
        );
    }
    opened.look_at(whole);
    opened.turn_the_wheel(on_a_wave, None, 120.0);
    assert_eq!(
        opened.zoom(),
        whole,
        "the list of the tracks scrolls instead"
    );
    let half = whole.closer(2.0, 0.5);
    for place in [on_the_bar, on_a_wave] {
        opened.look_at(half);
        opened.turn_the_wheel(place, Some(Key::Shift), -60.0);
        let zoom = opened.zoom();
        assert!(zoom.from() > half.from() && zoom.span() == half.span());
    }
}

#[test]
fn a_closer_view_follows_the_playhead_until_someone_looks_away() {
    let app = TestApp::new("player-zoom-follow");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let zoom = Zoom::whole(LENGTH).closer(6.0, 0.0);
    opened.look_at(zoom);
    opened.press(" ");
    let plays_to = |seconds: f64| {
        player.reaches(seconds);
        opened.player().tick();
        opened.settle();
        seen(opened.zoom())
    };
    assert_eq!(plays_to(9.9), (0.0, 10.0));
    assert_eq!(plays_to(10.1), (9.1, 19.1));
    let played = opened.player_shown().get_played();
    assert!((played - 0.1).abs() < 0.01, "{played}");
    opened.look_at(zoom);
    assert_eq!(plays_to(11.0), (0.0, 10.0), "someone looked away");
    assert!(opened.player_shown().get_played() > 1.0);
    opened.press(" ");
    opened.press(Key::RightArrow);
    assert_eq!(
        seen(opened.zoom()),
        (11.0, 21.0),
        "a key shows where it goes"
    );
}

#[test]
fn a_cut_played_again_and_again_stays_in_sight() {
    let app = TestApp::new("player-zoom-repeat");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let kept = app
        .core
        .update(|settings| settings.player.at_cut_end = AtCutEnd::Repeat);
    kept.expect("settings");
    opened.player().change(|opened| {
        opened.move_edge(CutEdge::Start, 10.0);
        opened.move_edge(CutEdge::End, 30.0);
        opened.seek(29.9);
        opened.zoom = Zoom::whole(LENGTH).closer(6.0, 0.5);
        opened.toggle(AtCutEnd::Repeat);
    });
    player.reaches(30.1);
    opened.player().tick();
    assert_eq!(player.at(), (10.0, true));
    assert_eq!(seen(opened.zoom()), (9.0, 19.0));
}

#[test]
fn a_handle_out_of_sight_comes_back_with_the_keyboard_and_not_under_the_mouse() {
    let app = TestApp::new("player-zoom-handles");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let zoom = Zoom::whole(LENGTH).closer(6.0, 0.5);
    opened.look_at(zoom);
    let shown = opened.player_shown();
    assert!(shown.get_cut_from() < 0.0 && shown.get_cut_to() > 1.0);
    let handle = opened.item(AccessibleRole::Slider, "Début de la découpe");
    assert!(ask_focus(opened.window(), &handle));
    opened.settle();
    assert_eq!(seen(opened.zoom()), (0.0, 10.0));
    assert_eq!(shown.get_cut_from(), 0.0);

    let bar = opened.item(AccessibleRole::Slider, TIME_BAR);
    let start = inside(&bar, 0.0, 0.5);
    opened.drag(
        (start.0 - 4.0, start.1),
        (inside(&bar, 0.5, 0.5).0 - 4.0, start.1),
    );
    opened.settle();
    assert_eq!(seen(opened.zoom()), (0.0, 10.0));
    let from = shown.get_cut_from();
    assert!((from - 0.5).abs() < 0.01, "{from}");
    assert_eq!(shown.get_cut_start(), "00:05.00");
}

#[test]
fn another_clip_is_shown_whole() {
    let app = TestApp::new("player-zoom-other");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    opened.look_at(Zoom::whole(LENGTH).closer(6.0, 0.5));
    let path = "C:/clips/another.mp4".into();
    opened.play(Clip { path, ..clip() });
    assert_eq!(opened.zoom(), Zoom::whole(LENGTH));
}

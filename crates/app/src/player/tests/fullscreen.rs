use slint::LogicalPosition;
use slint::platform::{PointerEventButton, WindowEvent};

use super::*;

impl OnScreen {
    fn is_fullscreen(&self) -> bool {
        let shown = self.player_shown().get_fullscreen();
        assert_eq!(self.page.ui().window().is_fullscreen(), shown);
        shown
    }

    fn controls_hole(&self) -> Area {
        self.player().covers.get()[3]
    }

    fn on_the_video(&self) -> (f32, f32) {
        let video = self.player().area.get();
        (
            video.x + video.width / 2.0,
            video.y + video.height / 2.0 - 20.0,
        )
    }
}

#[test]
fn the_video_takes_the_whole_window_in_full_screen() {
    let app = TestApp::new("player-fullscreen");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let before = opened.player().area.get();
    opened.press("f");
    opened.settle();
    assert!(opened.is_fullscreen());
    let video = opened.player().area.get();
    assert_eq!((video.x, video.width), (0.0, 1180.0));
    let controls = opened.controls_hole();
    assert_eq!((controls.x, controls.width), (0.0, 1180.0));
    assert_eq!(controls.y + controls.height, 760.0);
    opened.press(Key::Escape);
    opened.settle();
    assert!(!opened.is_fullscreen());
    assert!(
        opened.player_shown().get_open(),
        "Esc only left full screen"
    );
    assert_eq!(opened.player().area.get(), before);
    assert!(opened.controls_hole().is_empty());
    opened.press(Key::Escape);
    assert!(!opened.player_shown().get_open());
}

#[test]
fn a_double_click_on_the_video_goes_to_full_screen_and_back() {
    let app = TestApp::new("player-double-click");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    for fullscreen in [true, false] {
        let place = opened.on_the_video();
        opened.click(place, PointerEventButton::Left);
        opened.click(place, PointerEventButton::Left);
        opened.settle();
        assert_eq!(opened.is_fullscreen(), fullscreen);
        assert!(!player.told().playing, "it plays as before");
        opened.screen.pass(1000);
    }
}

#[test]
fn the_controls_leave_the_video_alone_while_it_plays_and_come_back_with_the_mouse() {
    let app = TestApp::new("player-resting");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    opened.press("f");
    opened.screen.pass(3000);
    assert!(
        !opened.controls_hole().is_empty(),
        "a paused clip keeps them"
    );
    opened.press(" ");
    opened.screen.pass(3000);
    opened.settle();
    assert!(opened.controls_hole().is_empty());
    let (x, y) = opened.on_the_video();
    let position = LogicalPosition::new(x + 5.0, y);
    opened.screen.send(WindowEvent::PointerMoved { position });
    opened.settle();
    assert!(!opened.controls_hole().is_empty());
    opened.screen.pass(3000);
    opened.settle();
    assert!(opened.controls_hole().is_empty());
    opened.press(Key::RightArrow);
    opened.settle();
    assert!(!opened.controls_hole().is_empty());
}

#[test]
fn a_clip_that_goes_away_gives_the_window_back() {
    let app = TestApp::new("player-fullscreen-gone");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    opened.press("f");
    let removed = vec![clip().path];
    opened
        .page
        .receive(AppEvent::LibraryChanged(LibraryChange { removed }));
    opened.settle();
    assert!(!opened.is_fullscreen());
}

#[test]
fn the_other_actions_of_a_clip_wait_in_a_menu() {
    let app = TestApp::new("player-more-actions");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let listed = || {
        let rows = opened.items(AccessibleRole::ListItem);
        rows.iter().map(label).collect::<Vec<_>>()
    };
    let rail = listed().len();
    let rows = || listed().split_off(rail);
    opened.click_on(AccessibleRole::Button, "Plus d'actions");
    assert_eq!(rows(), ["Ouvrir l'emplacement", "Raccourcis clavier"]);
    let help = opened.item(AccessibleRole::ListItem, "Raccourcis clavier");
    opened.click(inside(&help, 0.5, 0.5), PointerEventButton::Left);
    assert!(rows()[0].starts_with("Lecture ou pause"), "{:?}", rows());
    opened.press(Key::Escape);
    opened.settle();
    assert!(rows().is_empty());
    let more = opened.item(AccessibleRole::Button, "Plus d'actions");
    assert!(has_focus(opened.window(), &more));
    opened.click_on(AccessibleRole::Button, "Plus d'actions");
    let reveal = opened.item(AccessibleRole::ListItem, "Ouvrir l'emplacement");
    opened.click(inside(&reveal, 0.5, 0.5), PointerEventButton::Left);
    opened.work_done();
    assert_ne!(
        opened.player_shown().get_error(),
        "",
        "there is no such file"
    );
}

#[test]
fn the_help_opened_from_the_menu_closes_with_the_keyboard() {
    let app = TestApp::new("player-help-closes");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let lines = || opened.items(AccessibleRole::ListItem).len();
    let rail = lines();
    for by_keys in [true, false] {
        opened.click_on(AccessibleRole::Button, "Plus d'actions");
        opened.settle();
        if by_keys {
            opened.press(Key::DownArrow);
            opened.settle();
            opened.press(Key::Return);
        } else {
            let help = opened.item(AccessibleRole::ListItem, "Raccourcis clavier");
            opened.click(inside(&help, 0.5, 0.5), PointerEventButton::Left);
        }
        opened.settle();
        assert!(lines() > rail + 10, "by keys: {by_keys}");
        opened.press(Key::Escape);
        opened.settle();
        assert_eq!(lines(), rail, "by keys: {by_keys}");
        opened.assert_focus(AccessibleRole::Button, "Plus d'actions");
    }
}

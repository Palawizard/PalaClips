use std::path::{Path, PathBuf};

use palaclips_app_core::view::destination::View;

use super::*;

struct Listed {
    opened: OnScreen,
    app: TestApp,
    paths: Vec<String>,
}

impl Listed {
    fn new(name: &str, from: Place) -> Self {
        let app = TestApp::new(name);
        for clip in ["first", "second", "third"] {
            app.video_clip(clip);
        }
        app.open_library();
        let clips = app.core.list_clips(&Default::default()).expect("clips");
        let paths: Vec<String> = clips.into_iter().map(|clip| clip.path).collect();
        assert_eq!(paths.len(), 3);
        let opened = OnScreen::at(&app, from);
        opened.work_done();
        let found = ClipToPlay::read(&app.core, &paths[0], false);
        opened.page.clip_found(found);
        opened.settle();
        Self { opened, app, paths }
    }

    fn turn(&self, key: Key) {
        self.opened.press(key);
        self.opened.work_done();
    }

    fn type_in(&self, typed: &str) {
        for letter in typed.chars() {
            self.opened.press(letter);
        }
    }

    fn plays(&self, index: usize) -> bool {
        self.opened.player().path().as_ref() == Some(&self.paths[index])
    }
}

#[test]
fn the_clips_follow_each_other_as_in_the_gallery() {
    let test = Listed::new("player-beside", Place::Gallery);
    test.turn(Key::PageUp);
    assert!(test.plays(0), "there is nothing before the first one");
    test.opened.player_shown().invoke_toggle_fullscreen();
    test.turn(Key::PageDown);
    assert!(test.plays(1));
    assert!(test.opened.player_shown().get_fullscreen());
    test.turn(Key::PageDown);
    test.turn(Key::PageDown);
    assert!(test.plays(2), "nor after the last one");
    test.turn(Key::PageUp);
    assert!(test.plays(1));
}

#[test]
fn the_clips_the_gallery_hides_are_passed_over() {
    let test = Listed::new("player-beside-filtered", Place::Gallery);
    for index in [0, 2] {
        let marked = test.app.core.set_clip_favorite(&test.paths[index], true);
        marked.expect("favorite");
    }
    Gallery::get(test.opened.page.ui()).invoke_toggle_favorites();
    test.turn(Key::PageDown);
    assert!(test.plays(2));
}

#[test]
fn the_way_back_stays_the_one_of_the_first_clip() {
    let test = Listed::new("player-beside-exit", Place::Status);
    test.turn(Key::PageDown);
    assert!(test.plays(1));
    test.opened.press(Key::Escape);
    assert!(!test.opened.player_shown().get_open());
    let view = Shell::get(test.opened.page.ui()).get_view_name();
    assert_eq!(view, View::Status.name_key());
}

#[test]
fn a_clip_that_went_away_is_said_without_closing_the_player() {
    let test = Listed::new("player-beside-gone", Place::Gallery);
    std::fs::remove_file(Path::new(&test.paths[1])).expect("remove");
    test.turn(Key::PageDown);
    assert!(test.plays(0));
    assert_ne!(test.opened.player_shown().get_error(), "");
}

#[test]
fn the_keys_act_on_the_clip_only_out_of_the_text_fields() {
    let test = Listed::new("player-keys-typing", Place::Gallery);
    let (opened, shown) = (&test.opened, test.opened.player_shown());
    shown.set_options_open(true);
    opened.settle();
    let name = opened.item(AccessibleRole::TextInput, "Nom du fichier");
    assert!(ask_focus(opened.window(), &name));
    for key in [
        Key::Delete,
        Key::PageDown,
        Key::End,
        Key::Delete,
        Key::DownArrow,
    ] {
        test.turn(key);
    }
    test.type_in("me");
    assert!(test.plays(0) && shown.get_open());
    assert!(!shown.get_muted() && !shown.get_exporting());
    assert_eq!(shown.get_overall_volume(), 100.0);
    assert!(shown.get_extract_name().ends_with("me"));
    shown.set_options_open(false);
    opened.settle();
    opened.press("c");
    assert!(test.app.shell.copied().is_empty(), "only with Ctrl");
}

#[test]
fn the_delete_key_puts_the_clip_in_the_bin_like_the_button() {
    let test = Listed::new("player-key-trash", Place::Gallery);
    test.opened.press(Key::Delete);
    test.opened.work_done();
    assert!(!test.opened.player_shown().get_open());
    let left = Gallery::get(test.opened.page.ui()).get_cards();
    assert_eq!(left.row_count(), 2);
}

#[test]
fn the_keys_copy_and_export_the_clip() {
    let test = Listed::new("player-key-export", Place::Gallery);
    let (opened, shown) = (&test.opened, test.opened.player_shown());
    opened.hold(&[Key::Control], "c");
    opened.work_done();
    assert_eq!(test.app.shell.copied(), [[PathBuf::from(&test.paths[0])]]);
    assert_ne!(shown.get_notice(), "");
    shown.invoke_toggle_fullscreen();
    opened.press("e");
    assert!(shown.get_exporting());
    assert!(
        !shown.get_fullscreen(),
        "the export is followed on the page"
    );
}

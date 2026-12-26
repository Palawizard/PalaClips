use std::path::{Path, PathBuf};

use palaclips_app_core::view::gallery::Notice;
use palaclips_engine::library::ClipQuery;

use super::recycle::on_disk;
use super::*;

fn renaming(opened: &Opened) -> Option<String> {
    let state = opened.gallery().state.borrow();
    state.renaming.as_ref().map(|name| name.path.clone())
}

#[test]
fn f2_renames_the_card_that_has_the_focus_among_several() {
    let app = TestApp::new("gallery-rename-among");
    let opened = Opened::with(&app, clips(0..60));
    opened.focus_first();
    opened.hold(&[Key::Control], "a");
    opened.hold(&[Key::Control], Key::RightArrow);
    opened.hold(&[Key::Control], Key::RightArrow);
    assert_eq!(opened.shown().get_selected(), 60);
    opened.press(Key::F2);
    assert_eq!(renaming(&opened), Some(clips(2..3)[0].path.clone()));
    let field = opened.item(AccessibleRole::TextInput, "Nouveau nom pour clip 2");
    assert!(has_focus(opened.window(), &field));
}

#[test]
fn a_name_refused_once_the_field_is_left_is_said_on_the_page() {
    let app = TestApp::new("gallery-rename-left");
    let opened = Opened::with(&app, clips(0..3));
    let gallery = opened.gallery();
    opened.focus_first();
    opened.press(Key::F2);
    let path = renaming(&opened).expect("renaming");
    gallery.rename("taken", true);
    gallery.name_changed(&path, Err(Localized::new("clip_name_taken")));
    opened.settle();
    assert_eq!(renaming(&opened), None);
    assert_ne!(opened.shown().get_error(), "");
    assert_eq!(opened.shown().get_rename_error(), "");
    opened.answer(Ok(clips(0..2)));
    assert_eq!(opened.titles().len(), 2, "the clips are read again");
}

#[test]
fn a_hidden_gallery_is_not_drawn_again() {
    let app = TestApp::new("gallery-hidden");
    let opened = Opened::with(&app, clips(0..3));
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.settle();
    assert_eq!(opened.cards(), []);
    opened.gallery().notify(Notice::Copied(1));
    opened.gallery().tell(Localized::new("disk_full"));
    opened.screen.pass(7000);
    opened.settle();
    assert_eq!(opened.cards(), []);
}

#[test]
fn an_answer_to_an_older_question_is_left_aside() {
    let app = TestApp::new("gallery-stale");
    let opened = Opened::with(&app, clips(0..3));
    let gallery = opened.gallery();
    let listing = |range| Listing {
        clips: clips(range),
        games: Vec::new(),
    };
    let older = gallery.state.borrow_mut().ask();
    let newer = gallery.state.borrow_mut().ask();
    gallery.loaded(older, Ok(listing(0..1)));
    opened.settle();
    assert_eq!(opened.titles().len(), 3);
    gallery.loaded(older, Err(Localized::new("library_loading")));
    opened.settle();
    assert_eq!(opened.shown().get_error(), "");
    gallery.loaded(newer, Ok(listing(0..2)));
    opened.settle();
    assert_eq!(opened.titles().len(), 2);
}

#[test]
fn a_row_of_the_menu_acts_on_the_clips_it_was_opened_for() {
    let app = TestApp::new("gallery-menu-row");
    let opened = Opened::with(&app, clips(0..5));
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::RightArrow);
    opened.click(opened.middle("clip 0,"), PointerEventButton::Right);
    let trash = opened.menu().len() - 1;
    opened.shown().invoke_choose(trash as i32);
    opened.settle();
    assert_eq!(opened.titles(), ["clip 2", "clip 3", "clip 4"]);
    assert!(opened.gallery().state.borrow().menu.is_none());
    opened.shown().invoke_choose(trash as i32);
    opened.settle();
    assert_eq!(opened.titles().len(), 3, "a closed menu acts on nothing");
}

#[test]
fn the_star_is_kept_in_the_library_for_every_chosen_clip() {
    let app = TestApp::new("gallery-star-kept");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b", "c"]));
    let shown = opened.paths();
    let stars = || {
        let star = |path: &PathBuf| {
            let clip = app.core.get_clip(&path.to_string_lossy()).expect("clip");
            clip.favorite
        };
        shown.iter().map(star).collect::<Vec<_>>()
    };
    opened.focus_first();
    opened.press("f");
    opened.work_done();
    assert_eq!(stars(), [true, false, false]);
    opened.hold(&[Key::Shift], Key::RightArrow);
    opened.press("f");
    opened.work_done();
    assert_eq!(stars(), [true, true, false], "a mixed choice gets them all");
    opened.press("f");
    opened.work_done();
    assert_eq!(stars(), [false, false, false]);
}

#[test]
fn a_clip_that_cannot_be_starred_is_named_and_the_others_are() {
    let app = TestApp::new("gallery-star-refused");
    let mut shown = on_disk(&app, &["a", "b"]);
    shown.push(listed_clip("unknown", NEWEST_MS));
    let opened = Opened::with(&app, shown);
    opened.focus_first();
    opened.hold(&[Key::Control], "a");
    assert_eq!(opened.selected().len(), 3);
    opened.press("f");
    opened.work_done();
    let error = opened.shown().get_error();
    assert!(error.contains("unknown.mp4"), "{error}");
    let stars: Vec<_> = opened.cards().iter().map(|card| card.favorite).collect();
    assert_eq!(stars.iter().filter(|star| **star).count(), 2);
}

#[test]
fn a_new_name_is_given_to_the_file() {
    let app = TestApp::new("gallery-rename-file");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b"]));
    let before = opened.paths()[0].clone();
    opened.focus_first();
    opened.press(Key::F2);
    opened.gallery().rename("victoire", false);
    opened.gallery().rename("victoire", true);
    opened.work_done();
    let after = before.with_file_name("victoire.mp4");
    assert!(after.exists() && !before.exists());
    let clips = app.core.list_clips(&ClipQuery::default()).expect("clips");
    let named = clips.iter().filter(|clip| clip.name == "victoire");
    assert_eq!(named.count(), 1, "sent once, Enter then the lost focus");
    assert!(Path::new(&clips[0].path).exists());
}

#[test]
fn the_filter_of_a_game_with_no_clip_left_stays_in_the_list_of_games() {
    let app = TestApp::new("gallery-game-gone");
    on_disk(&app, &["a"]);
    let games = |game: Option<&str>| {
        let query = ClipQuery {
            game: game.map(Into::into),
            ..ClipQuery::default()
        };
        app.core.clip_listing(&query).expect("listing").games
    };
    assert_eq!(games(None), ["Jeu"]);
    assert_eq!(games(Some("Jeu")), ["Jeu"]);
    assert_eq!(games(Some("Parti")), ["Parti", "Jeu"]);
}

#[test]
fn ctrl_c_copies_the_files_of_the_chosen_clips_and_says_so() {
    let app = TestApp::new("gallery-copy");
    let opened = Opened::with(&app, on_disk(&app, &["a", "b", "c"]));
    let shown = opened.paths();
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::RightArrow);
    opened.hold(&[Key::Control], "c");
    opened.work_done();
    let mut copied = app.shell.copied();
    assert_eq!(copied.len(), 1);
    copied[0].sort();
    let mut chosen = shown[..2].to_vec();
    chosen.sort();
    assert_eq!(copied[0], chosen);
    assert!(!Gallery::get(opened.page.ui()).get_notice().is_empty());
}

#[test]
fn an_unreadable_gallery_asks_for_its_clips_again() {
    let app = TestApp::new("gallery-reload");
    let opened = Opened::empty(&app);
    opened.answer(Err(Localized::new("library_loading")));
    assert_eq!(opened.shown().get_state(), GalleryState::Unreadable);
    let before = opened.gallery().state.borrow_mut().ask();
    opened.shown().invoke_reload();
    let after = opened.gallery().state.borrow_mut().ask();
    assert_eq!(after, before + 2, "the button asked once in between");
    opened.answer(Ok(clips(0..3)));
    opened.assert_card_focus("clip 0,");
}

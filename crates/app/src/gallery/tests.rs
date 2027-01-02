use std::ops::Range;

use palaclips_app_core::AppEvent;
use palaclips_app_core::clips::Trashed;
use palaclips_app_core::left_aside::LeftAside;
use palaclips_app_core::testing::{TestApp, delete_once_free, listed_clip};
use palaclips_engine::library::ClipKind;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::private_unstable_api::re_exports::AccessibleRole;
use slint::{LogicalPosition, Model, SharedString};

use super::*;
use crate::testing::{Opened, has_focus, inside, is_whole, label, read_without_a_role};
use crate::ui::{Compress, Menus, Place, Shell};

// Noon in London on 14 November 2023: an hour of clips is on the same day.
mod changes;
mod joining;
mod outcomes;
mod recycle;
mod selecting;

const NEWEST_MS: u64 = 1_699_963_200_000;
const MINUTE_MS: u64 = 60_000;

fn clips(range: Range<u64>) -> Vec<Clip> {
    range
        .map(|index| Clip {
            game: if index % 2 == 0 { "Jeu" } else { "Autre" }.into(),
            tracks: vec!["Mix complet".into(), "Micro".into()],
            ..listed_clip(&format!("clip {index}"), NEWEST_MS - index * MINUTE_MS)
        })
        .collect()
}

impl Opened {
    fn empty(app: &TestApp) -> Self {
        Self::at(app, Place::Gallery)
    }

    fn with(app: &TestApp, clips: Vec<Clip>) -> Self {
        let opened = Self::empty(app);
        opened.answer(Ok(clips));
        opened
    }

    fn answer(&self, clips: Result<Vec<Clip>, Localized>) {
        let request = self.gallery().state.borrow_mut().ask();
        let games = vec!["Autre".into(), "Jeu".into()];
        let listing = clips.map(|clips| Listing { clips, games });
        self.gallery().loaded(request, listing);
        self.settle();
    }

    fn gallery(&self) -> &Rc<GalleryPage> {
        self.page.gallery()
    }

    fn shown(&self) -> Gallery<'_> {
        Gallery::get(self.page.ui())
    }

    fn cards(&self) -> Vec<GalleryCard> {
        self.shown().get_cards().iter().collect()
    }

    fn titles(&self) -> Vec<String> {
        let cards = self.cards().into_iter();
        cards.map(|card| card.title.into()).collect()
    }

    fn selected(&self) -> Vec<String> {
        let cards = self.cards().into_iter().filter(|card| card.selected);
        cards.map(|card| card.title.into()).collect()
    }

    fn middle(&self, title: &str) -> (f32, f32) {
        inside(&self.item(AccessibleRole::ListItem, title), 0.25, 1.0 / 3.0)
    }

    fn focus_first(&self) {
        let focus = self.gallery().state.borrow_mut().focus_here();
        self.gallery().give_focus(Some(focus));
        self.settle();
    }

    #[track_caller]
    fn assert_card_focus(&self, title: &str) {
        self.assert_focus(AccessibleRole::ListItem, title);
    }

    fn menu(&self) -> Vec<String> {
        let rows = Menus::get(self.page.ui()).get_rows();
        rows.iter().map(|row| row.text.into()).collect()
    }
}

#[test]
fn the_page_says_what_it_shows() {
    let app = TestApp::new("gallery-states");
    let opened = Opened::empty(&app);
    let shown = opened.shown();
    assert_eq!(shown.get_state(), GalleryState::Loading);
    opened.answer(Err(Localized::new("library_loading")));
    assert_eq!(shown.get_state(), GalleryState::Unreadable);
    assert_ne!(shown.get_error(), "");
    opened.answer(Ok(Vec::new()));
    assert_eq!(shown.get_state(), GalleryState::NoClips);
    assert_eq!(shown.get_error(), "", "the clips can be read again");
    shown.invoke_toggle_favorites();
    opened.answer(Ok(Vec::new()));
    assert_eq!(shown.get_state(), GalleryState::NoMatch);
    opened.answer(Ok(clips(0..3)));
    assert_eq!(shown.get_state(), GalleryState::Clips);
    assert_eq!(shown.get_count(), "3 clips");
    opened.answer(Err(Localized::new("library_loading")));
    assert_eq!(shown.get_state(), GalleryState::Clips);
    assert_ne!(shown.get_error(), "");
    assert_eq!(read_without_a_role(opened.window()), Vec::<String>::new());
}

#[test]
fn a_card_says_what_the_clip_is() {
    let app = TestApp::new("gallery-card");
    let mut listed = clips(0..2);
    listed[0].kind = ClipKind::Recording;
    listed[0].favorite = true;
    let opened = Opened::with(&app, listed);
    let cards = opened.cards();
    let first = &cards[0];
    assert_eq!(
        (first.title.as_str(), first.game.as_str()),
        ("clip 0", "Jeu")
    );
    assert!(first.recording && first.favorite && !first.selected);
    assert_eq!(
        (first.favorite_label.as_str(), first.standing.as_str()),
        ("Retirer des favoris", "Favoris")
    );
    assert_eq!(
        (cards[1].favorite_label.as_str(), cards[1].standing.as_str()),
        ("Ajouter aux favoris", "")
    );
    assert_eq!(first.duration, "00:30");
    assert_eq!(first.tracks.iter().collect::<Vec<_>>(), [0, 1]);
    assert!(!cards[1].recording && !cards[1].favorite);
    let card = opened.item(AccessibleRole::ListItem, "clip 0, Jeu");
    assert_eq!(label(&card), first.description.as_str());
}

#[test]
fn only_the_cards_near_the_window_exist() {
    let app = TestApp::new("gallery-many");
    let opened = Opened::with(&app, clips(0..5000));
    assert!(opened.cards().len() < 40, "{}", opened.cards().len());
    assert_eq!(opened.shown().get_total(), 5000);
    let height = opened.shown().get_grid_height();
    assert!(height > 100_000.0);
    opened.shown().set_content_y(-height / 2.0);
    opened.settle();
    let cards = opened.cards();
    assert!(cards.len() < 40, "{}", cards.len());
    assert!(cards.iter().any(|card| (2000..3000).contains(&card.index)));
}

#[test]
fn the_arrows_reach_the_cards_out_of_view() {
    let app = TestApp::new("gallery-arrows");
    let opened = Opened::with(&app, clips(0..60));
    opened.focus_first();
    opened.assert_card_focus("clip 0,");
    opened.press(Key::RightArrow);
    opened.assert_card_focus("clip 1,");
    for _ in 0..8 {
        opened.press(Key::DownArrow);
        let index = opened.gallery().state.borrow().focus.index;
        opened.assert_card_focus(&format!("clip {index},"));
    }
    assert!(opened.shown().get_content_y() < -500.0);
    for _ in 0..8 {
        opened.press(Key::UpArrow);
    }
    opened.assert_card_focus("clip 1,");
}

#[test]
fn the_focus_comes_back_from_far_away_with_an_arrow() {
    let app = TestApp::new("gallery-far");
    let opened = Opened::with(&app, clips(0..500));
    opened.focus_first();
    opened.shown().set_content_y(-9000.0);
    opened.settle();
    let card = opened.item(AccessibleRole::ListItem, "clip 0,");
    assert!(has_focus(opened.window(), &card), "the keyboard is lost");
    opened.press(Key::RightArrow);
    opened.assert_card_focus("clip 1,");
}

#[test]
fn the_keys_select_like_the_explorer() {
    let app = TestApp::new("gallery-select");
    let opened = Opened::with(&app, clips(0..12));
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::RightArrow);
    opened.hold(&[Key::Shift], Key::RightArrow);
    assert_eq!(opened.selected(), ["clip 0", "clip 1", "clip 2"]);
    assert_eq!(opened.shown().get_selected_text(), "3 clips sélectionnés");
    opened.hold(&[Key::Control], Key::RightArrow);
    opened.assert_card_focus("clip 3,");
    assert_eq!(opened.shown().get_selected(), 3);
    opened.hold(&[Key::Control], " ");
    assert_eq!(opened.shown().get_selected(), 4);
    opened.press(Key::Escape);
    assert_eq!(opened.shown().get_selected(), 0);
    opened.hold(&[Key::Control], "a");
    assert_eq!(opened.shown().get_selected(), 12);
    opened.press(Key::LeftArrow);
    assert_eq!(opened.shown().get_selected(), 0);
}

#[test]
fn the_mouse_selects_one_clip_or_several() {
    let app = TestApp::new("gallery-mouse");
    let opened = Opened::with(&app, clips(0..12));
    let left = PointerEventButton::Left;
    for title in ["clip 0,", "clip 2,"] {
        let place = opened.middle(title);
        opened.screen.send(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        opened.click(place, left);
        opened.screen.send(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
    }
    assert_eq!(opened.selected(), ["clip 0", "clip 2"]);
    opened.click(opened.middle("clip 1,"), left);
    assert_eq!(opened.selected(), ["clip 1"]);
    opened.assert_card_focus("clip 1,");
}

#[test]
fn one_click_plays_a_clip_only_when_asked_and_never_while_selecting() {
    let app = TestApp::new("gallery-one-click");
    let opened = Opened::with(&app, clips(0..6));
    let asked = Rc::new(RefCell::new(Vec::<String>::new()));
    let heard = asked.clone();
    opened
        .shown()
        .on_open(move |path| heard.borrow_mut().push(path.into()));
    let left = PointerEventButton::Left;
    opened.click(opened.middle("clip 0,"), left);
    assert_eq!(asked.take(), Vec::<String>::new());
    let first = opened.cards()[0].path.to_string();

    app.core
        .update(|settings| settings.player.play_on_click = true)
        .expect("settings");
    Shell::get(opened.page.ui()).set_play_on_click(true);
    opened.settle();
    opened.click(opened.middle("clip 0,"), left);
    assert_eq!(asked.take(), [first.as_str()]);

    let place = opened.middle("clip 2,");
    let position = LogicalPosition::new(place.0, place.1);
    let control = || SharedString::from(Key::Control);
    for event in [
        WindowEvent::KeyPressed { text: control() },
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed {
            position,
            button: left,
        },
        WindowEvent::KeyPressRepeated { text: control() },
        WindowEvent::PointerReleased {
            position,
            button: left,
        },
        WindowEvent::KeyReleased { text: control() },
    ] {
        opened.screen.send(event);
    }
    opened.settle();
    assert_eq!(asked.take(), Vec::<String>::new());
    assert_eq!(opened.shown().get_selected(), 1);
    opened.press(Key::Return);
    assert_eq!(asked.take().len(), 1);
}

#[test]
fn a_menu_acts_on_the_whole_selection_or_on_the_card_below_it() {
    let app = TestApp::new("gallery-menu");
    let opened = Opened::with(&app, clips(0..6));
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::RightArrow);
    let right = PointerEventButton::Right;
    opened.click(opened.middle("clip 0,"), right);
    assert_eq!(opened.menu().len(), 6);
    opened.press(Key::Escape);
    opened.assert_card_focus("clip 0,");
    assert_eq!(opened.shown().get_selected(), 2);
    opened.click(opened.middle("clip 3,"), right);
    assert_eq!(opened.menu().len(), 9);
    assert_eq!(opened.shown().get_selected(), 0);
    opened.press(Key::Escape);
    opened.assert_card_focus("clip 3,");
}

#[test]
fn a_menu_opened_halfway_down_the_smallest_window_shows_all_its_rows() {
    let app = TestApp::new("gallery-menu-halfway");
    let opened = Opened::with(&app, clips(0..6));
    opened.resize(900, 600);
    let card = opened.item(AccessibleRole::ListItem, "clip 0,");
    let across = inside(&card, 0.5, 0.5).0;
    opened.click((across, 300.0), PointerEventButton::Right);
    for name in opened.menu() {
        let row = opened.item(AccessibleRole::ListItem, &name);
        assert!(is_whole(opened.window(), &row), "{name}");
    }
}

#[test]
fn the_clips_do_not_move_below_an_open_menu() {
    let app = TestApp::new("gallery-menu-late");
    let opened = Opened::with(&app, clips(0..4));
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::F10);
    assert!(Menus::get(opened.page.ui()).get_open());
    opened.answer(Ok(clips(2..4)));
    assert_eq!(opened.titles().len(), 4);
    assert!(opened.gallery().state.borrow().menu.is_some());
    opened.press(Key::Escape);
    assert!(!opened.gallery().state.borrow().is_late(), "read again");
    opened.answer(Ok(clips(2..4)));
    assert_eq!(opened.titles(), ["clip 2", "clip 3"]);
    opened.assert_card_focus("clip 2,");
}

#[test]
fn a_clip_is_renamed_in_its_card() {
    let app = TestApp::new("gallery-rename");
    let opened = Opened::with(&app, clips(0..4));
    let (gallery, shown) = (opened.gallery(), opened.shown());
    opened.focus_first();
    opened.press(Key::RightArrow);
    opened.press(Key::F2);
    let field = opened.item(AccessibleRole::TextInput, "Nouveau nom pour clip 1");
    assert!(has_focus(opened.window(), &field));
    opened.press(Key::Escape);
    opened.assert_card_focus("clip 1,");
    opened.press(Key::F2);
    opened.press("x");
    opened.press(Key::Return);
    assert!(
        gallery
            .state
            .borrow()
            .renaming
            .as_ref()
            .is_some_and(|name| name.sent)
    );
    let path = opened.cards()[1].path.to_string();
    gallery.name_changed(&path, Err(Localized::new("clip_name_taken")));
    opened.settle();
    assert_ne!(shown.get_rename_error(), "");
    let field = opened.item(AccessibleRole::TextInput, "Nouveau nom");
    assert!(
        has_focus(opened.window(), &field),
        "the name can be corrected"
    );
    gallery.name_changed(&path, Ok(listed_clip("x", NEWEST_MS)));
    opened.settle();
    assert_eq!(opened.titles()[1], "x");
    opened.assert_card_focus("x,");
}

#[test]
fn an_empty_or_unchanged_name_changes_nothing() {
    let app = TestApp::new("gallery-same-name");
    let opened = Opened::with(&app, clips(0..2));
    for name in ["", "  ", " clip 0 "] {
        opened.focus_first();
        opened.press(Key::F2);
        opened.gallery().rename(name, false);
        opened.settle();
        assert!(opened.gallery().state.borrow().renaming.is_none());
        opened.assert_card_focus("clip 0,");
    }
}

#[test]
fn trashed_clips_can_come_back_until_the_notice_is_gone() {
    let app = TestApp::new("gallery-undo");
    let opened = Opened::with(&app, clips(0..6));
    let shown = opened.shown();
    opened.focus_first();
    opened.press(Key::RightArrow);
    opened.hold(&[Key::Shift], Key::RightArrow);
    opened.press(Key::Delete);
    assert_eq!(opened.titles(), ["clip 0", "clip 3", "clip 4", "clip 5"]);
    assert_eq!(shown.get_trash_notice(), "2 clips partent à la Corbeille.");
    opened.assert_card_focus("clip 3,");
    opened.answer(Ok(clips(0..6)));
    assert_eq!(opened.titles().len(), 4, "read again while they wait");
    shown.invoke_undo();
    opened.answer(Ok(clips(0..6)));
    assert_eq!(shown.get_trash_notice(), "");
    assert_eq!(opened.titles().len(), 6);
    opened.assert_card_focus("clip 1,");
}

#[test]
fn the_time_to_undo_ends_with_its_notice() {
    let app = TestApp::new("gallery-trash");
    let opened = Opened::with(&app, clips(0..3));
    opened.focus_first();
    opened.press(Key::Delete);
    let undo = opened.item(AccessibleRole::Button, "Annuler");
    assert!(crate::testing::ask_focus(opened.window(), &undo));
    opened.settle();
    opened.screen.pass(7000);
    opened.settle();
    assert_eq!(opened.shown().get_trash_notice(), "");
    opened.assert_card_focus("clip 1,");
    opened.answer(Ok(clips(0..3)));
    assert_eq!(opened.titles(), ["clip 1", "clip 2"], "still leaving");
    let path = clips(0..1)[0].path.clone();
    let refused = Trashed {
        refused: LeftAside::of_all(Localized::new("clip_unknown")),
        ..Trashed::default()
    };
    opened.gallery().trashed(&[path], refused);
    opened.answer(Ok(clips(0..3)));
    assert_eq!(opened.titles().len(), 3, "it could not be deleted");
    assert_ne!(opened.shown().get_error(), "");
}

#[test]
fn the_last_clip_gone_gives_the_focus_to_the_search() {
    let app = TestApp::new("gallery-last");
    let opened = Opened::with(&app, clips(0..1));
    opened.focus_first();
    opened.press(Key::Delete);
    assert_eq!(opened.shown().get_state(), GalleryState::NoClips);
    let search = opened.item(AccessibleRole::TextInput, "Rechercher");
    assert!(has_focus(opened.window(), &search));
}

#[test]
fn the_page_forgets_nothing_in_the_trash_when_it_is_left() {
    let app = TestApp::new("gallery-left");
    let opened = Opened::with(&app, clips(0..3));
    opened.focus_first();
    opened.press(Key::Delete);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.settle();
    assert!(opened.gallery().state.borrow().trash.due_at().is_none());
    assert_eq!(opened.cards(), []);
    Shell::get(opened.page.ui()).invoke_open_view(Place::Gallery);
    opened.answer(Ok(clips(0..3)));
    assert_eq!(opened.titles(), ["clip 1", "clip 2"], "still leaving");
    assert_eq!(opened.shown().get_trash_notice(), "");
}

#[test]
fn a_filter_starts_again_from_the_top() {
    let app = TestApp::new("gallery-filter");
    let opened = Opened::with(&app, clips(0..60));
    let shown = opened.shown();
    opened.hold(&[], Key::Escape);
    opened.focus_first();
    opened.hold(&[Key::Control], "a");
    shown.set_content_y(-1000.0);
    opened.settle();
    shown.invoke_pick_game(2);
    opened.settle();
    assert_eq!((shown.get_content_y(), shown.get_selected()), (0.0, 0));
    assert_eq!(shown.get_game(), 2);
    let query = |page: &GalleryPage| {
        let state = page.state.borrow();
        state.filters.query(&page.calendar())
    };
    assert_eq!(query(opened.gallery()).game.as_deref(), Some("Jeu"));
    shown.set_search(" but ".into());
    shown.invoke_searched();
    assert_eq!(query(opened.gallery()).search.as_deref(), None);
    opened.screen.pass(200);
    assert_eq!(query(opened.gallery()).search.as_deref(), Some("but"));
    opened.answer(Ok(Vec::new()));
    shown.invoke_clear_filters();
    opened.answer(Ok(clips(0..60)));
    assert_eq!((shown.get_search().as_str(), shown.get_game()), ("", 0));
    opened.assert_card_focus("clip 0,");
}

#[test]
fn a_clip_deleted_elsewhere_leaves_the_focus_at_its_place() {
    let app = TestApp::new("gallery-gone");
    let opened = Opened::with(&app, clips(0..5));
    opened.focus_first();
    opened.press(Key::RightArrow);
    let mut left = clips(0..5);
    left.remove(1);
    opened.answer(Ok(left));
    opened.assert_card_focus("clip 2,");
}

#[test]
fn a_new_clip_does_not_take_the_focus_away() {
    let app = TestApp::new("gallery-new");
    let opened = Opened::with(&app, clips(1..5));
    opened.focus_first();
    opened.answer(Ok(clips(0..5)));
    opened.assert_card_focus("clip 1,");
    let search = opened.item(AccessibleRole::TextInput, "Rechercher");
    assert!(crate::testing::ask_focus(opened.window(), &search));
    opened.settle();
    opened.answer(Ok(clips(1..5)));
    let search = opened.item(AccessibleRole::TextInput, "Rechercher");
    assert!(has_focus(opened.window(), &search), "someone is typing");
}

#[test]
fn the_page_reads_its_clips_again_once_they_stop_changing() {
    let app = TestApp::new("gallery-changes");
    let opened = Opened::with(&app, clips(0..2));
    let before = opened.gallery().state.borrow_mut().ask();
    let change = LibraryChange {
        removed: Vec::new(),
    };
    opened.page.receive(AppEvent::LibraryChanged(change));
    std::thread::sleep(Duration::from_millis(300));
    opened.screen.pass(300);
    assert_eq!(opened.gallery().state.borrow_mut().ask(), before + 2);
}

#[test]
fn a_star_is_drawn_without_reading_the_clips_again() {
    let app = TestApp::new("gallery-star");
    let opened = Opened::with(&app, clips(0..3));
    let paths = [opened.cards()[1].path.to_string()];
    opened.gallery().state.borrow_mut().starred(&paths, true);
    opened.gallery().draw();
    let stars: Vec<bool> = opened.cards().iter().map(|card| card.favorite).collect();
    assert_eq!(stars, [false, true, false]);
}

#[test]
fn the_keys_change_nothing_while_a_key_of_windows_is_held() {
    let app = TestApp::new("gallery-windows-key");
    let opened = Opened::with(&app, clips(0..3));
    opened.focus_first();
    for held in [Key::Alt, Key::Meta] {
        opened.hold(&[held], Key::Delete);
        opened.hold(&[held], Key::RightArrow);
    }
    assert_eq!(opened.titles().len(), 3);
    opened.assert_card_focus("clip 0,");
}

#[test]
fn a_screen_reader_can_give_the_focus_to_every_control() {
    let app = TestApp::new("gallery-screen-reader");
    let opened = Opened::with(&app, clips(0..8));
    assert_eq!(opened.cards().len(), 8);
    assert_eq!(opened.reach_every_control(), 55);
}

#[test]
fn every_language_fits_in_the_smallest_window() {
    let app = TestApp::new("gallery-languages");
    let opened = Opened::with(&app, clips(0..3));
    opened.resize(900, 600);
    opened.assert_every_language_fits(&app);
    opened.focus_first();
    opened.hold(&[Key::Control], "a");
    assert_eq!(opened.selected().len(), 3);
    opened.assert_every_language_fits(&app);
    opened.shown().invoke_toggle_favorites();
    opened.answer(Ok(Vec::new()));
    opened.assert_every_language_fits(&app);
}

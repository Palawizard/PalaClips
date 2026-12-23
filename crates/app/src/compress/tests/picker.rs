use palaclips_app_core::clips::Listing;
use palaclips_app_core::testing::listed_clip;
use palaclips_engine::library::Clip;

use super::*;
use crate::ui::{ClipPicker, PickerCard};

fn clips(count: u64) -> Vec<Clip> {
    let clip = |index| listed_clip(&format!("clip {index}"), 1_699_963_200_000 - index * 60_000);
    (0..count).map(clip).collect()
}

impl Opened {
    fn picker(&self) -> ClipPicker<'_> {
        ClipPicker::get(self.page.ui())
    }

    fn offer(&self, clips: Vec<Clip>) {
        let request = self.compress().picker.state.borrow_mut().ask();
        let games = vec!["Jeu".into()];
        let listing = Listing { clips, games };
        self.compress().picker.loaded(request, Ok(listing));
        self.settle();
    }

    fn choose_from(&self, clips: Vec<Clip>) {
        self.click_on(AccessibleRole::Button, "Choisir des clips");
        self.work_done();
        self.offer(clips);
    }

    fn offered(&self) -> Vec<PickerCard> {
        self.picker().get_cards().iter().collect()
    }

    fn picked(&self) -> Vec<String> {
        let cards = self.offered().into_iter().filter(|card| card.picked);
        cards.map(|card| card.title.into()).collect()
    }

    fn click_card(&self, title: &str) {
        let card = inside(&self.item(AccessibleRole::ListItem, title), 0.5, 0.5);
        self.click(card, PointerEventButton::Left);
    }
}

#[test]
fn clips_of_the_library_are_chosen_then_added() {
    let app = TestApp::with_engine("picker-add");
    let video = app.video_clip("ace");
    app.open_library();
    let opened = Opened::at(&app, Place::Compress);
    opened.click_on(AccessibleRole::Button, "Choisir des clips");
    opened.assert_focus(AccessibleRole::TextInput, "Rechercher");
    opened.work_done();
    assert_eq!(
        opened.offered().len(),
        1,
        "{:?}",
        opened.picker().get_error()
    );
    assert!(!opened.picker().get_ready());
    opened.click_card("ace");
    assert_eq!(opened.picker().get_add_label(), "Ajouter (1)");
    assert!(opened.picker().get_summary().starts_with("1 clip"));
    opened.click_on(AccessibleRole::Button, "Ajouter (1)");
    opened.planned();
    assert!(!opened.picker().get_open());
    let paths = opened
        .drafts()
        .into_iter()
        .map(|row| PathBuf::from(row.path.as_str()));
    assert_eq!(paths.collect::<Vec<_>>(), [video]);
    opened.assert_focus(AccessibleRole::Button, "Choisir des clips");
    opened.press(Key::Return);
    opened.work_done();
    assert!(
        opened.picked().is_empty(),
        "a new choice starts from nothing"
    );
}

#[test]
fn the_keys_move_choose_and_add() {
    let (_app, opened) = page("picker-keys");
    opened.choose_from(clips(8));
    opened.click_card("clip 1");
    opened.assert_focus(AccessibleRole::ListItem, "clip 1");
    opened.press(Key::RightArrow);
    opened.assert_focus(AccessibleRole::ListItem, "clip 2");
    opened.press(Key::RightArrow);
    opened.hold(&[Key::Shift], " ");
    assert_eq!(opened.picked(), ["clip 1", "clip 2", "clip 3"]);
    opened.press(" ");
    assert_eq!(opened.picked(), ["clip 1", "clip 2"]);
    opened.press(Key::Home);
    opened.assert_focus(AccessibleRole::ListItem, "clip 0");
    opened.press(Key::End);
    opened.assert_focus(AccessibleRole::ListItem, "clip 7");
    opened.hold(&[Key::Control], "a");
    assert_eq!(opened.picked().len(), 8);
    opened.press(Key::Return);
    assert!(!opened.picker().get_open());
    assert_eq!(opened.drafts().len(), 8);
}

#[test]
fn a_far_clip_is_reached_and_keeps_the_focus() {
    let (_app, opened) = page("picker-far");
    opened.choose_from(clips(300));
    assert!(opened.offered().len() < 60, "only what is seen is drawn");
    opened.click_card("clip 0");
    opened.press(Key::End);
    opened.assert_focus(AccessibleRole::ListItem, "clip 299");
    opened.press(Key::UpArrow);
    opened.press(Key::Home);
    opened.assert_focus(AccessibleRole::ListItem, "clip 0");
    let fewer = clips(300).split_off(1);
    opened.offer(fewer);
    opened.assert_focus(AccessibleRole::ListItem, "clip 1");
    opened.offer(Vec::new());
    opened.assert_focus(AccessibleRole::TextInput, "Rechercher");
}

#[test]
fn the_clips_on_screen_stay_when_one_arrives_while_the_focus_is_elsewhere() {
    let (_app, opened) = page("picker-scrolled");
    opened.choose_from(clips(299));
    opened.click_card("clip 0");
    opened.press(Key::Tab);
    opened.picker().set_content_y(-3_000.0);
    opened.settle();
    let on_screen = |opened: &Opened| {
        let cards = opened.offered().into_iter();
        cards.filter(|card| card.y >= 3_000.0).count()
    };
    let before = on_screen(&opened);
    assert!(before > 0);
    let mut more = clips(300);
    more.rotate_right(1);
    opened.offer(more);
    assert_eq!(opened.picker().get_content_y(), -3_000.0);
    assert_eq!(on_screen(&opened), before);
}

#[test]
fn escape_closes_the_box_and_leaves_the_queue_as_it_was() {
    let (_app, opened) = page("picker-escape");
    opened.choose_from(clips(3));
    opened.click_card("clip 1");
    opened.press(Key::Escape);
    assert!(!opened.picker().get_open() && opened.offered().is_empty());
    assert!(opened.drafts().is_empty());
    opened.assert_focus(AccessibleRole::Button, "Choisir des clips");
    opened.choose_from(clips(3));
    opened.click_on(AccessibleRole::Button, "Annuler");
    assert!(!opened.picker().get_open());
}

#[test]
fn the_filters_say_when_nothing_is_left() {
    let app = TestApp::with_engine("picker-filters");
    app.video_clip("ace");
    app.video_clip("clutch");
    app.open_library();
    let opened = Opened::at(&app, Place::Compress);
    opened.click_on(AccessibleRole::Button, "Choisir des clips");
    opened.work_done();
    assert_eq!(opened.offered().len(), 2);
    opened.type_over("clu");
    opened.screen.pass(200);
    opened.work_done();
    let titles: Vec<_> = opened
        .offered()
        .iter()
        .map(|card| card.title.clone())
        .collect();
    assert_eq!(titles, ["clutch"]);
    opened.picker().invoke_toggle_favorites();
    opened.work_done();
    assert!(opened.picker().get_nothing() && opened.offered().is_empty());
    opened.click_on(AccessibleRole::Button, "Annuler");
    opened.click_on(AccessibleRole::Button, "Choisir des clips");
    opened.work_done();
    assert_eq!(opened.picker().get_search(), "clu", "the filters are kept");
}

#[test]
fn the_focus_stays_in_the_box() {
    let (_app, opened) = page("picker-focus");
    opened.choose_from(clips(3));
    opened.hold(&[Key::Shift], Key::Backtab);
    opened.assert_focus(AccessibleRole::Button, "Annuler");
    opened.press(Key::Tab);
    opened.assert_focus(AccessibleRole::TextInput, "Rechercher");
    opened.click_card("clip 0");
    opened.click_on(AccessibleRole::TextInput, "Rechercher");
    opened.hold(&[Key::Shift], Key::Backtab);
    opened.assert_focus(AccessibleRole::Button, "Ajouter (1)");
    assert_eq!(read_without_a_role(opened.window()), Vec::<String>::new());
}

#[test]
fn leaving_the_page_closes_the_box() {
    let (_app, opened) = page("picker-leave");
    opened.choose_from(clips(3));
    Shell::get(opened.page.ui()).invoke_open_view(Place::Gallery);
    opened.settle();
    assert!(!opened.picker().get_open());
    opened.click_on(AccessibleRole::TextInput, "Rechercher");
    opened.assert_focus(AccessibleRole::TextInput, "Rechercher");
}

#[test]
fn every_language_fits_in_the_smallest_window() {
    let app = TestApp::with_engine("picker-languages");
    let opened = Opened::at(&app, Place::Compress);
    opened.resize(900, 600);
    opened.choose_from(clips(5));
    opened.click_card("clip 1");
    opened.assert_every_language_fits(&app);
}

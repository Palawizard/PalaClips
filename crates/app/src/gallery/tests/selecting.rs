use std::path::PathBuf;

use palaclips_app_core::view::gallery::Notice;

use super::recycle::on_disk;
use super::*;
use crate::drag::DRAGGED;

const LEFT: PointerEventButton = PointerEventButton::Left;

impl Opened {
    fn check(&self, title: &str) {
        let card = self.item(AccessibleRole::ListItem, title);
        let origin = inside(&card, 0.0, 0.0);
        self.click((origin.0 + 16.0, origin.1 + 16.0), LEFT);
    }

    fn bar(&self) -> bool {
        self.shown().get_selection_bar()
    }

    fn opened_clips(&self) -> Rc<RefCell<Vec<String>>> {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let heard = asked.clone();
        let shown = self.shown();
        shown.on_open(move |path| heard.borrow_mut().push(path.into()));
        asked
    }
}

#[test]
fn the_round_box_of_a_card_adds_it_to_the_selection() {
    let app = TestApp::new("gallery-boxes");
    let opened = Opened::with(&app, clips(0..6));
    let asked = opened.opened_clips();
    opened.check("clip 0,");
    opened.check("clip 2,");
    assert_eq!(opened.selected(), ["clip 0", "clip 2"]);
    opened.check("clip 0,");
    assert_eq!(opened.selected(), ["clip 2"]);
    assert_eq!(asked.take(), Vec::<String>::new());
}

#[test]
fn the_play_button_opens_the_clip_with_one_click_and_the_card_with_two() {
    let app = TestApp::new("gallery-play-button");
    let opened = Opened::with(&app, clips(0..6));
    let asked = opened.opened_clips();
    let card = opened.item(AccessibleRole::ListItem, "clip 1,");
    let path = clips(1..2)[0].path.clone();
    let size = card.geometry().size;
    let play = inside(&card, 0.5, size.width * 9.0 / 32.0 / size.height);
    opened.click(play, LEFT);
    assert_eq!(asked.take(), [path.as_str()]);
    assert_eq!(opened.shown().get_selected(), 0);
    opened.click(play, PointerEventButton::Right);
    assert_eq!(opened.menu().len(), 9);
    opened.press(Key::Escape);
    opened.screen.pass(1000);
    opened.click(opened.middle("clip 1,"), LEFT);
    assert_eq!(asked.take(), Vec::<String>::new());
    opened.click(opened.middle("clip 1,"), LEFT);
    assert_eq!(asked.take(), [path.as_str()]);
}

#[test]
fn the_play_button_only_selects_with_ctrl_or_shift() {
    let app = TestApp::new("gallery-play-picks");
    let opened = Opened::with(&app, clips(0..6));
    let asked = opened.opened_clips();
    let play = |title: &str| {
        let card = opened.item(AccessibleRole::ListItem, title);
        let size = card.geometry().size;
        inside(&card, 0.5, size.width * 9.0 / 32.0 / size.height)
    };
    let held = |key: Key, title: &str| {
        let text: SharedString = key.into();
        opened
            .screen
            .send(WindowEvent::KeyPressed { text: text.clone() });
        opened.click(play(title), LEFT);
        opened.screen.send(WindowEvent::KeyReleased { text });
        opened.settle();
    };
    held(Key::Control, "clip 0,");
    held(Key::Shift, "clip 2,");
    assert_eq!(opened.selected(), ["clip 0", "clip 1", "clip 2"]);
    assert_eq!(asked.take(), Vec::<String>::new());
    opened.click(play("clip 1,"), LEFT);
    assert_eq!(asked.take(), [clips(1..2)[0].path.as_str()]);
}

#[test]
fn the_bar_copies_stars_and_compresses_every_selected_clip() {
    let app = TestApp::new("gallery-bar-all");
    let files = ["a", "b", "c"].map(|name| app.clip(name));
    let opened = Opened::with(&app, on_disk(&app, &[]));
    opened.check("app-core-a,");
    opened.check("app-core-c,");
    let copies = opened.items(AccessibleRole::Button).into_iter();
    let copy = copies
        .filter(|item| label(item) == "Copier le fichier")
        .last();
    let copy = inside(&copy.expect("copy"), 0.5, 0.5);
    opened.click(copy, LEFT);
    opened.work_done();
    let mut copied = app.shell.copied().concat();
    copied.sort();
    assert_eq!(copied, [files[0].clone(), files[2].clone()]);
    let stars = opened.items(AccessibleRole::Button).into_iter();
    let bar = stars.filter(|item| label(item) == "Ajouter aux favoris");
    let bar = bar.last().expect("the bar comes after the cards");
    opened.click(inside(&bar, 0.5, 0.5), LEFT);
    opened.work_done();
    let starred = |clip: &PathBuf| {
        let clip = app.core.get_clip(&clip.to_string_lossy());
        clip.expect("clip").favorite
    };
    assert_eq!(files.each_ref().map(starred), [true, false, true]);
    opened.click_on(AccessibleRole::Button, "Compresser");
    opened.work_done();
    let drafts = crate::ui::Compress::get(opened.page.ui()).get_drafts();
    assert_eq!(drafts.row_count(), 2);
}

#[test]
fn everything_selected_is_only_what_the_filters_show() {
    let app = TestApp::new("gallery-select-filtered");
    let opened = Opened::with(&app, on_disk(&app, &["ace", "win", "winner"]));
    opened.shown().set_search("win".into());
    opened.shown().invoke_searched();
    opened.screen.pass(1000);
    opened.work_done();
    assert_eq!(opened.cards().len(), 2);
    opened.check("app-core-win,");
    opened.click_on(AccessibleRole::Button, "Tout sélectionner");
    assert_eq!(opened.shown().get_selected(), 2);
    assert!(opened.selected().iter().all(|name| name.contains("win")));
}

#[test]
fn the_bar_waits_for_the_end_of_a_double_click_and_moves_no_clip() {
    let app = TestApp::new("gallery-bar");
    let opened = Opened::with(&app, clips(0..60));
    opened.shown().set_content_y(-300.0);
    opened.settle();
    let whole = opened.cards().into_iter().find(|card| card.y > 310.0);
    let title = whole.expect("card").title.to_string() + ",";
    let before = opened.middle(&title);
    opened.click(before, LEFT);
    assert_eq!(opened.shown().get_selected(), 1);
    assert!(!opened.bar(), "the second press would fall on it");
    opened.screen.pass(600);
    opened.settle();
    assert!(opened.bar());
    assert_eq!(opened.middle(&title), before);
    opened.click(before, LEFT);
    assert!(opened.bar(), "it is there already");
    opened.press(Key::Escape);
    assert!(!opened.bar());
    assert_eq!(opened.middle(&title), before);
}

#[test]
fn the_selection_is_kept_until_the_button_is_released_on_one_of_its_clips() {
    let app = TestApp::new("gallery-kept");
    let opened = Opened::with(&app, clips(0..6));
    opened.focus_first();
    opened.hold(&[Key::Shift], Key::RightArrow);
    let (x, y) = opened.middle("clip 1,");
    let (position, button) = (LogicalPosition::new(x, y), LEFT);
    let send = |event| {
        opened.screen.send(event);
        opened.settle();
        opened.selected()
    };
    send(WindowEvent::PointerMoved { position });
    let pressed = send(WindowEvent::PointerPressed { position, button });
    assert_eq!(pressed, ["clip 0", "clip 1"]);
    let released = send(WindowEvent::PointerReleased { position, button });
    assert_eq!(released, ["clip 1"]);
}

#[test]
fn the_bar_acts_on_every_clip_selected_and_the_sort_stays() {
    let app = TestApp::new("gallery-bar-acts");
    let opened = Opened::with(&app, clips(0..6));
    opened.resize(900, 600);
    opened.check("clip 0,");
    let press = |name: &str| opened.click_on(AccessibleRole::Button, name);
    let has = |name: &str| {
        let buttons = opened.items(AccessibleRole::Button);
        buttons.iter().any(|item| label(item) == name)
    };
    assert!(!has("Assembler"), "one clip is not enough");
    press("Tout sélectionner");
    assert_eq!(opened.shown().get_selected(), 6);
    assert!(has("Assembler"));
    opened.item(AccessibleRole::Combobox, "Tri");
    press("Mettre à la Corbeille");
    assert_eq!(opened.titles(), Vec::<String>::new());
    let told = opened.shown().get_trash_notice();
    assert_eq!(told, "6 clips partent à la Corbeille.");
    assert!(!opened.bar());
}

#[test]
fn one_message_shows_at_a_time_and_a_hidden_notice_keeps_its_time() {
    let app = TestApp::new("gallery-one-message");
    let opened = Opened::with(&app, clips(0..6));
    let shown = opened.shown();
    let said = || {
        [
            shown.get_trash_notice(),
            shown.get_error(),
            shown.get_notice(),
        ]
        .map(|text| !text.is_empty())
    };
    let before = opened.middle("clip 4,");
    opened.focus_first();
    opened.press(Key::Delete);
    opened.gallery().notify(Notice::Copied(1));
    opened.settle();
    assert_eq!(said(), [true, false, false]);
    assert_eq!(opened.middle("clip 5,"), before, "no clip moved for it");
    opened.screen.pass(6100);
    opened.settle();
    assert_eq!(said(), [false, false, true]);
    opened.screen.pass(6100);
    opened.settle();
    assert_eq!(said(), [false, false, false], "its time is over");

    opened.focus_first();
    opened.press(Key::Delete);
    opened.gallery().notify(Notice::Copied(1));
    shown.invoke_undo();
    opened.settle();
    assert_eq!(said(), [false, false, true]);
    opened.screen.pass(6100);
    opened.settle();
    assert_eq!(said(), [false, false, false], "after an undo too");

    opened.gallery().notify(Notice::Copied(1));
    opened.gallery().tell(Localized::new("clip_unknown"));
    opened.settle();
    assert_eq!(said(), [false, true, false]);
}

#[test]
fn a_notice_hidden_by_a_deletion_does_not_end_with_the_one_before() {
    let app = TestApp::new("gallery-second-notice");
    let opened = Opened::with(&app, clips(0..6));
    let shown = opened.shown();
    opened.gallery().notify(Notice::Copied(1));
    opened.screen.pass(3000);
    opened.focus_first();
    opened.press(Key::Delete);
    opened.gallery().notify(Notice::Copied(2));
    opened.screen.pass(4000);
    opened.settle();
    assert_ne!(shown.get_trash_notice(), "");
    opened.screen.pass(2100);
    opened.settle();
    assert_eq!(shown.get_trash_notice(), "");
    assert_ne!(shown.get_notice(), "", "it had not been seen yet");
}

#[test]
fn a_card_or_the_whole_selection_is_dragged_out_of_the_window() {
    let app = TestApp::new("gallery-drag");
    let files = ["a", "b", "c"].map(|name| app.clip(name));
    let opened = Opened::with(&app, on_disk(&app, &[]));
    let asked = opened.opened_clips();
    let dragged = || {
        opened.work_done();
        let mut all = DRAGGED.take();
        all.iter_mut().for_each(|files| files.sort());
        all
    };
    let (a, c) = (opened.middle("app-core-a,"), opened.middle("app-core-c,"));
    opened.drag(a, (a.0 + 5.0, a.1));
    assert_eq!(dragged(), Vec::<Vec<PathBuf>>::new(), "a hand that shakes");
    opened.drag(a, (a.0 + 30.0, a.1));
    assert_eq!(dragged(), [vec![files[0].clone()]]);
    opened.check("app-core-b,");
    assert_eq!(opened.selected().len(), 2);
    opened.drag(a, (a.0, a.1 + 30.0));
    assert_eq!(dragged(), [files[..2].to_vec()]);
    assert_eq!(opened.selected().len(), 2, "a drag leaves the selection");
    opened.drag(c, (c.0 + 30.0, c.1));
    assert_eq!(dragged(), [vec![files[2].clone()]]);
    let card = opened.item(AccessibleRole::ListItem, "app-core-c,");
    let size = card.geometry().size;
    let play = inside(&card, 0.5, size.width * 9.0 / 32.0 / size.height);
    opened.drag(play, (play.0 + 15.0, play.1));
    assert_eq!(dragged(), [vec![files[2].clone()]]);
    assert_eq!(asked.take(), Vec::<String>::new());
}

#[test]
fn a_clip_that_has_left_the_disk_is_not_dragged() {
    let app = TestApp::new("gallery-drag-gone");
    let file = app.clip("a");
    let opened = Opened::with(&app, on_disk(&app, &[]));
    delete_once_free(file);
    let place = opened.middle("app-core-a,");
    opened.drag(place, (place.0 + 30.0, place.1));
    opened.work_done();
    assert_eq!(DRAGGED.take(), Vec::<Vec<PathBuf>>::new());
    assert_ne!(opened.shown().get_error(), "");
}

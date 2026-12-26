use super::*;
use crate::i18n::Language;
use crate::testing::listed_clip;
use crate::view::time::Zone;

const NOW: u64 = 1_774_778_400_000;

fn calendar() -> Calendar {
    Calendar {
        language: Language::Fr,
        zone: Zone::named("UTC"),
        now_ms: NOW,
    }
}

fn clips(names: &[&str]) -> Vec<Clip> {
    names.iter().map(|name| listed_clip(name, NOW)).collect()
}

fn path(name: &str) -> String {
    listed_clip(name, NOW).path
}

fn listing(names: &[&str]) -> Result<Listing, Localized> {
    Ok(Listing {
        clips: clips(names),
        games: Vec::new(),
    })
}

fn answered(state: &mut State, answer: Result<Listing, Localized>) -> Option<FocusTo> {
    let request = state.ask();
    state.loaded(request, answer, &calendar())
}

fn showing(names: &[&str]) -> State {
    let mut state = State {
        width: 800.0,
        view: Viewport {
            top: 0.0,
            height: 400.0,
        },
        ..State::default()
    };
    assert_eq!(answered(&mut state, listing(names)), None);
    state
}

fn names(state: &State) -> Vec<&str> {
    let clips = state.listed().iter();
    clips.map(|clip| clip.name.as_str()).collect()
}

fn many() -> State {
    let many: Vec<String> = (0..60).map(|index| format!("clip {index}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    showing(&many)
}

#[test]
fn only_the_answer_to_the_last_question_is_listed() {
    let mut state = showing(&["a"]);
    let old = state.ask();
    let last = state.ask();
    state.loaded(old, listing(&["old"]), &calendar());
    assert_eq!(names(&state), ["a"]);
    state.loaded(last, listing(&["last"]), &calendar());
    assert_eq!(names(&state), ["last"]);
}

#[test]
fn a_list_that_comes_below_an_open_menu_is_asked_again_once_it_closes() {
    let mut state = showing(&["a"]);
    state.menu = Some(OpenMenu {
        targets: clips(&["a"]),
        actions: Vec::new(),
    });
    answered(&mut state, listing(&["b"]));
    assert_eq!(names(&state), ["a"]);
    assert!(!state.is_late(), "the menu is still open");
    state.menu = None;
    assert!(state.is_late());
    state.ask();
    assert!(!state.is_late());
}

#[test]
fn the_focus_follows_its_clip_then_goes_to_the_one_at_its_place() {
    let mut state = showing(&["a", "b", "c"]);
    state.took_focus(1);
    assert_eq!(answered(&mut state, listing(&["new", "a", "b", "c"])), None);
    assert_eq!(state.focus.index, 2);
    let next = answered(&mut state, listing(&["new", "a", "c"]));
    assert_eq!(next, Some(FocusTo::Card));
    assert_eq!(state.focus.path, Some(path("c")));
    let none_left = answered(&mut state, listing(&[]));
    assert_eq!(none_left, Some(FocusTo::Search));
}

#[test]
fn a_clip_that_leaves_takes_no_focus_from_another_place() {
    let mut state = showing(&["a", "b"]);
    assert_eq!(answered(&mut state, listing(&["b"])), None);
    assert!(!state.focus.held);
}

#[test]
fn deleted_clips_stay_hidden_until_they_come_back_with_the_focus() {
    let mut state = showing(&["a", "b", "c"]);
    let first = state.hide(&clips(&["b"]), &calendar(), Instant::now());
    assert!(first.is_empty(), "nothing waited before");
    assert_eq!(names(&state), ["a", "c"]);
    assert_eq!(state.focus.path, Some(path("c")));
    answered(&mut state, listing(&["a", "b", "c"]));
    assert_eq!(names(&state), ["a", "c"]);
    state.undo_trash();
    assert!(state.trash_notice.is_none());
    let back = answered(&mut state, listing(&["a", "b", "c"]));
    assert_eq!(back, Some(FocusTo::Card));
    assert_eq!(state.focus.path, Some(path("b")));
}

#[test]
fn a_second_deletion_sends_the_first_one_and_keeps_it_hidden_until_it_is_done() {
    let mut state = showing(&["a", "b", "c"]);
    let none = state.hide(&clips(&["a"]), &calendar(), Instant::now());
    assert!(none.is_empty());
    let sent = state.hide(&clips(&["b"]), &calendar(), Instant::now());
    assert_eq!(sent, [path("a")]);
    state.throwing(&sent);
    answered(&mut state, listing(&["a", "b", "c"]));
    assert_eq!(names(&state), ["c"]);
    assert!(state.throws_away(&path("a")) && state.throws_away(&path("b")));
    state.thrown(&sent);
    assert!(!state.throws_away(&path("a")));
    answered(&mut state, listing(&["a", "b", "c"]));
    assert_eq!(names(&state), ["a", "c"], "Windows kept it");
}

#[test]
fn an_unreadable_list_keeps_the_clips_and_answers_who_waits_for_the_focus() {
    let mut state = showing(&["a"]);
    let error = Localized::new("library_loading");
    assert_eq!(answered(&mut state, Err(error.clone())), None);
    assert_eq!(
        (names(&state), &state.list_error),
        (vec!["a"], &Some(error))
    );
    state.focus_after_load();
    let failed = answered(&mut state, Err(Localized::new("library_loading")));
    assert_eq!(failed, Some(FocusTo::Card));
}

#[test]
fn the_card_with_the_focus_exists_even_out_of_view() {
    let mut state = many();
    let near = state.placed().len();
    assert!(near < 60, "only what is near the window");
    state.took_focus(59);
    let placed = state.placed();
    assert_eq!(placed.len(), near + 1);
    assert_eq!(placed.last().map(|card| card.index), Some(59));
}

#[test]
fn tab_reaches_the_focused_card_or_else_the_first_one_in_view() {
    let mut state = many();
    state.took_focus(1);
    assert_eq!(state.tab_stop(&state.placed()), 1);
    state.took_focus(59);
    assert_eq!(state.tab_stop(&state.placed()), 0);
    state.view.top = 1000.0;
    state.took_focus(0);
    let first = state.tab_stop(&state.placed());
    let height = state.grid.as_ref().expect("grid").layout().height;
    let card = state.placed().into_iter().find(|card| card.index == first);
    let card = card.expect("card");
    assert!(card.y + height > 1000.0 && card.y < 1400.0, "{card:?}");
}

#[test]
fn an_arrow_drops_extends_or_keeps_the_selection() {
    let mut state = many();
    state.took_focus(0);
    state.pick(5, Pick::Toggle);
    let mut go = |how| {
        assert_eq!(state.go(Step::Right, how), Some(FocusTo::Card));
        (state.focus.index, state.selected().len())
    };
    assert_eq!(go(Move::Alone), (1, 0));
    assert_eq!(go(Move::Extend), (2, 2));
    assert_eq!(go(Move::KeepSelection), (3, 2));
}

#[test]
fn a_renamed_clip_keeps_its_focus_and_its_selection() {
    let mut state = showing(&["a", "b"]);
    state.took_focus(1);
    state.pick(1, Pick::Toggle);
    state.renamed(&path("b"), listed_clip("victoire", NOW));
    assert_eq!(names(&state), ["a", "victoire"]);
    assert_eq!(state.focus.path, Some(path("victoire")));
    assert_eq!(state.selected().len(), 1);
}

#[test]
fn a_page_that_is_left_forgets_its_selection_and_its_messages() {
    let mut state = showing(&["a"]);
    state.took_focus(0);
    state.select_all();
    state.error = Some(Localized::new("disk_full"));
    state.hidden();
    assert!(state.selection.is_empty() && state.error.is_none() && !state.focus.held);
    assert_eq!(
        names(&state),
        ["a"],
        "the clips are shown at once next time"
    );
}

#[test]
fn an_error_behind_the_notice_about_the_recycle_bin_is_kept_until_it_is_read() {
    let mut state = showing(&["a", "b"]);
    let thrown = clips(&["a"]);
    let _ = state.hide(&thrown, &calendar(), Instant::now());
    state.error = Some(Localized::new("disk_full"));
    assert!(matches!(state.message(), Some(Message::Trash(_))));
    state.forget_messages();
    assert!(state.error.is_some(), "nobody has read it");

    state.trash_notice = None;
    assert!(matches!(state.message(), Some(Message::Error(_))));
    assert!(state.unread_error().is_none(), "it is on screen");
    state.forget_messages();
    assert!(state.message().is_none());

    let _ = state.hide(&clips(&["b"]), &calendar(), Instant::now());
    state.error = Some(Localized::new("disk_full"));
    assert_eq!(state.unread_error().expect("unread").code, "disk_full");
    assert!(state.error.is_none());
}

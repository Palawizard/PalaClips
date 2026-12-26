use palaclips_app_core::compress::JobState;
use palaclips_app_core::i18n::LanguageSetting;
use palaclips_app_core::notice::Opens;
use palaclips_app_core::view::navigation::Move;
use slint::platform::PointerEventButton;
use slint::private_unstable_api::re_exports::ItemRc;

use super::origin::Exported;
use super::*;

const REPLACE: &str = "Remplacer le clip";

fn asked(test: &Exported) -> bool {
    test.opened.player_shown().get_replace_asked()
}

fn ask(test: &Exported) {
    test.opened.click_on(AccessibleRole::Button, REPLACE);
    test.opened.settle();
}

fn confirm(test: &Exported) -> ItemRc {
    let buttons = test.opened.items(AccessibleRole::Button).into_iter();
    let mut named = buttons.filter(|item| label(item) == "Remplacer");
    named.next().expect("button")
}

fn works(test: &Exported) -> bool {
    test.opened.player_shown().get_exporting()
}

#[test]
fn replacing_is_asked_first_and_giving_up_changes_nothing() {
    let test = Exported::new("player-replace-asked");
    let opened = &test.opened;
    for gives_up in [Key::Escape, Key::Return] {
        ask(&test);
        assert!(asked(&test) && !works(&test));
        opened.assert_focus(AccessibleRole::Button, "Annuler");
        opened.press(gives_up);
        opened.settle();
        assert!(!asked(&test) && !works(&test));
        opened.assert_focus(AccessibleRole::Button, REPLACE);
    }
    assert!(test.app.core.player().ask_before_replacing);
    assert!(test.app.shell.recycled().is_empty());
}

#[test]
fn the_question_is_answered_with_the_keyboard() {
    let test = Exported::new("player-replace-keys");
    let opened = &test.opened;
    ask(&test);
    opened.press(Key::Tab);
    assert!(has_focus(opened.window(), &confirm(&test)));
    opened.press(Key::Tab);
    opened.assert_focus(AccessibleRole::Checkbox, "Ne plus demander");
    opened.press(Key::Backtab);
    test.write(|_| {
        opened.press(Key::Return);
        opened.settle();
        opened.assert_focus(AccessibleRole::Button, "Exporter");
    });
    assert!(!asked(&test));
    assert_eq!(test.app.shell.recycled().len(), 1);
    assert!(test.app.core.player().ask_before_replacing);
}

#[test]
fn a_question_that_is_not_to_be_asked_again_comes_back_with_the_setting() {
    let test = Exported::new("player-replace-never-asked");
    ask(&test);
    let never = "Ne plus demander";
    test.opened.click_on(AccessibleRole::Checkbox, never);
    let place = inside(&confirm(&test), 0.5, 0.5);
    test.write(|_| test.opened.click(place, PointerEventButton::Left));
    assert!(!test.app.core.player().ask_before_replacing);
    test.opened.work_done();
    test.write(|_| test.opened.click_on(AccessibleRole::Button, REPLACE));
    assert!(!asked(&test));
    assert_eq!(test.app.shell.recycled().len(), 2);
    test.opened.work_done();
    let kept = test.app.core.update(|settings| {
        settings.player.ask_before_replacing = true;
    });
    kept.expect("settings");
    ask(&test);
    assert!(asked(&test));
}

#[test]
fn a_choice_that_is_not_kept_is_still_said_once_the_clip_is_replaced() {
    let test = Exported::new("player-replace-not-kept");
    let blocked = test.app.dir.join("settings.json.tmp");
    std::fs::create_dir(&blocked).expect("block the writing");
    test.write(|shown| shown.invoke_replace_original(false));
    test.opened.work_done();
    assert_eq!(test.app.shell.recycled().len(), 1);
    assert_ne!(test.opened.player_shown().get_error(), "");
}

#[test]
fn giving_up_keeps_the_question_even_once_the_box_is_ticked() {
    let test = Exported::new("player-replace-ticked");
    let opened = &test.opened;
    let ticked = || {
        let never = opened.item(AccessibleRole::Checkbox, "Ne plus demander");
        never
            .accessible_string_property(AccessibleStringProperty::Checked)
            .is_some_and(|checked| checked == "true")
    };
    for gives_up in [Key::Escape, Key::Return] {
        ask(&test);
        assert!(!ticked());
        opened.click_on(AccessibleRole::Checkbox, "Ne plus demander");
        assert!(ticked());
        if gives_up == Key::Return {
            opened.click_on(AccessibleRole::Button, "Annuler");
        } else {
            opened.press(gives_up);
        }
        opened.settle();
        assert!(!asked(&test) && !works(&test));
        assert!(test.app.core.player().ask_before_replacing);
    }
}

#[test]
fn the_question_names_the_file_that_goes_to_the_bin() {
    let test = Exported::new("player-replace-named");
    let named = |name: &str| {
        let texts = test.opened.items(AccessibleRole::Text).into_iter();
        texts.filter(|item| label(item) == name).count()
    };
    let before = named("clip");
    ask(&test);
    assert_eq!(named("clip"), before + 1);
    test.opened.press(Key::Escape);
    test.export();
    test.opened.work_done();
    ask(&test);
    assert!(named("clip_extrait") > 0);
    test.replace();
    let recycled = test.app.shell.recycled();
    assert!(recycled[0].ends_with("clip_extrait_original.mp4"));
    assert!(test.clip.exists());
}

#[test]
fn the_question_goes_away_when_another_clip_takes_the_page() {
    let app = TestApp::new("player-replace-other");
    let other = app.video_clip("other");
    let test = Exported::on(app);
    ask(&test);
    let other = other.to_string_lossy().into_owned();
    test.opened.page.show_noticed(&Opens::Clip(other));
    test.opened.work_done();
    assert_eq!(test.playing(), "other");
    assert!(!asked(&test));
    assert!(test.app.shell.recycled().is_empty());
}

#[test]
fn a_clip_is_replaced_even_without_a_name_for_the_extract() {
    let test = Exported::new("player-replace-nameless");
    let shown = test.opened.player_shown();
    shown.set_extract_name("  ".into());
    shown.invoke_name_edited();
    assert!(!shown.get_ready());
    test.replace();
    assert_eq!(test.app.shell.recycled().len(), 1);
}

#[test]
fn the_question_goes_away_with_its_clip_or_for_the_one_about_quitting() {
    let test = Exported::new("player-replace-one-question");
    let page = &test.opened.page;
    ask(&test);
    test.app.held_job("a.mp4", JobState::Queued);
    let question = test.app.core.quit_question().expect("question");
    page.ask_to_quit(question);
    assert!(!asked(&test));
    test.opened.settle();
    page.retrace(Move::Back);
    test.opened.settle();
    assert!(page.player().is_open(), "the question comes first");
    Shell::get(page.ui()).invoke_stay_open();
    test.opened.settle();
    ask(&test);
    assert!(asked(&test));
    page.player().discard();
    assert!(!asked(&test));
}

#[test]
fn the_side_buttons_of_the_mouse_wait_for_the_answer() {
    let test = Exported::new("player-replace-mouse");
    let opened = &test.opened;
    ask(&test);
    for step in [Move::Back, Move::Forward] {
        opened.page.retrace(step);
        opened.settle();
        assert!(asked(&test) && opened.player_shown().get_open());
    }
    opened.press(Key::Escape);
    opened.settle();
    opened.page.retrace(Move::Back);
    opened.settle();
    assert!(!opened.player_shown().get_open());
    assert!(test.app.shell.recycled().is_empty());
}

#[test]
fn every_language_fits_in_the_question() {
    let test = Exported::new("player-replace-languages");
    test.opened.resize(900, 600);
    test.opened.player_shown().set_replace_asked(true);
    test.opened.assert_every_language_fits(&test.app);
}

#[test]
fn the_buttons_stay_beside_the_options_in_a_small_window() {
    let test = Exported::new("player-export-beside");
    let opened = &test.opened;
    let edge = |role, key: &str, across| {
        let name = match key {
            "" => String::new(),
            key => i18n::text(test.app.core.language(), key),
        };
        inside(&opened.item(role, &name), across, 0.5).0
    };
    for language in [
        LanguageSetting::Fr,
        LanguageSetting::En,
        LanguageSetting::Es,
        LanguageSetting::ZhCn,
    ] {
        let chosen = |settings: &mut settings::Settings| settings.language = language;
        test.app.core.update(chosen).expect("language");
        opened.page.refresh();
        let after = [
            (false, AccessibleRole::Button, "gallery.compress"),
            (true, AccessibleRole::ProgressIndicator, ""),
        ];
        // The page is 84 px narrower, and changes at 900 and 1000 px.
        let widths = [900, 984, 1084].into_iter();
        let cases = widths.flat_map(|width| after.map(|next| (width, next)));
        for (width, (running, role, key)) in cases {
            opened.resize(width, 600);
            opened
                .player()
                .change(|opened| opened.export.running = running);
            opened.settle();
            let options = edge(AccessibleRole::Button, "export.options", 1.0);
            let next = edge(role, key, 0.0);
            assert!(
                options + 8.0 <= next,
                "{language:?} {width} {key}: {options} {next}"
            );
        }
    }
}

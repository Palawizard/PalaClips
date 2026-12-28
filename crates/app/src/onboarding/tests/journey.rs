use palaclips_app_core::AppEvent;
use palaclips_app_core::i18n::LanguageSetting;
use palaclips_engine::config::OutputResolution;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::EngineEvent;
use slint::Model;
use slint::private_unstable_api::re_exports::AccessibleStringProperty;

use super::trial::without_its_screen;
use super::*;
use crate::dialogs::PICKED;
use crate::testing::{is_whole, read_without_a_role};
use crate::ui::{GeneralSettings, Motion};

#[test]
fn nothing_of_the_app_is_shown_before_the_first_launch_is_over() {
    let app = TestApp::new("first-launch-alone");
    let mut opened = Opened::on_screens(&app);
    assert_eq!(opened.title(), "Quel écran capturer ?");
    assert!(opened.items(AccessibleRole::Navigation).is_empty());
    let names: Vec<String> = opened.items(BUTTON).iter().map(label).collect();
    assert_eq!(names, ["Passer la configuration", "Continuer"]);

    opened.click_on(BUTTON, "Passer");
    opened.work_done();
    assert!(!app.core.onboarding_needed());
    assert!(!opened.wizard().get_open());
    opened.assert_focus(AccessibleRole::ListItem, "État");
    opened.start_again(&app);
    assert!(!opened.wizard().get_open());
}

#[test]
fn what_is_answered_after_the_first_launch_was_skipped_changes_nothing() {
    let app = TestApp::with_engine("first-launch-skipped");
    let opened = Opened::first_launch(&app);
    opened.click_on(BUTTON, "Passer");
    let arrivals = opened.wizard().get_arrivals();
    opened.computer_says(Ok(vec![encoder(true, false)]), &["Micro façade"]);
    assert_eq!(opened.wizard().get_arrivals(), arrivals);
    assert!(!opened.wizard().get_open());
    opened.assert_focus(AccessibleRole::ListItem, "État");
}

#[test]
fn an_answer_kept_after_the_first_launch_was_skipped_leads_nowhere() {
    let app = TestApp::with_engine("first-launch-left");
    let opened = Opened::at_question(&app, Question::Duration);
    opened.wizard().invoke_pick(3);
    opened.wizard().invoke_skip();
    let arrivals = opened.wizard().get_arrivals();
    opened.answered();
    assert_eq!(app.core.config().replay.duration_secs, 300);
    assert_eq!(opened.wizard().get_arrivals(), arrivals);
    assert!(!opened.wizard().get_open());
}

#[test]
fn an_end_that_cannot_be_saved_is_said_then_left_all_the_same() {
    let app = TestApp::new("first-launch-stuck");
    let opened = Opened::on_screens(&app);
    let blocked = app.dir.join("settings.json.tmp");
    std::fs::create_dir(&blocked).expect("block the writing");
    opened.click_on(BUTTON, "Passer");
    assert!(opened.wizard().get_open());
    assert_ne!(opened.footer_error(), "");
    opened.click_on(BUTTON, "Passer");
    opened.work_done();
    assert!(!opened.wizard().get_open());
    assert!(
        app.core.onboarding_needed(),
        "asked again at the next launch"
    );
    opened.assert_focus(AccessibleRole::ListItem, "État");
}

#[test]
fn an_end_that_cannot_be_saved_arms_the_replay_once_it_is_left() {
    let app = without_its_screen("first-launch-stuck-armed");
    app.start_engine();
    let arms = app
        .core
        .update(|settings| settings.engine.replay.arm_on_startup = true);
    arms.expect("settings");
    let opened = Opened::on_screens(&app);
    let blocked = app.dir.join("settings.json.tmp");
    std::fs::create_dir(&blocked).expect("block the writing");
    let refused = |event: &AppEvent| {
        matches!(event, AppEvent::Engine(EngineEvent::Alert { text, .. })
            if text.code == "replay_arm_failed")
    };
    opened.click_on(BUTTON, "Passer");
    opened.work_done();
    assert!(!app.shell.events().iter().any(refused));
    opened.click_on(BUTTON, "Passer");
    app.shell.wait_for(refused);
}

#[test]
fn the_first_launch_starts_again_when_the_window_was_closed_on_it() {
    let app = TestApp::new("first-launch-closed");
    let mut opened = Opened::on_screens(&app);
    opened.forward();
    assert!(opened.page.may_close());
    opened.start_again(&app);
    assert!(opened.wizard().get_open());
}

// What the computer answers changes with the machine, not that an answer comes.
#[test]
fn the_computer_is_asked_and_its_answer_ends_the_wait() {
    let app = TestApp::new("first-launch-asked");
    let opened = Opened::first_launch(&app);
    assert_eq!(opened.step_asked(), OnboardingStep::Loading);
    crate::window::begin(&opened.page);
    opened.work_done();
    assert_ne!(opened.step_asked(), OnboardingStep::Loading);
}

#[test]
fn what_goes_wrong_elsewhere_is_said_under_the_question_and_kept_for_later() {
    let app = TestApp::with_engine("first-launch-elsewhere");
    let opened = Opened::at_question(&app, Question::Mix);
    let error = Localized::new("internal_error");
    opened.page.fail(error.clone());
    assert_ne!(opened.footer_error(), "");
    let alerts = app.core.status().expect("status").alerts;
    assert!(alerts.iter().any(|alert| alert.text == error));
}

#[test]
fn a_screen_refused_while_the_next_answer_is_kept_is_still_said() {
    let app = TestApp::with_engine("first-launch-late-refusal");
    let opened = Opened::on_screens(&app);
    opened.forward();
    opened.click_on(BUTTON, "Oui");
    let refused = Localized::new("internal_error");
    opened.page.fail_from(Owner::Capture, refused);
    opened.answered();
    assert!(opened.title().starts_with("Mettre aussi ta voix"));
    assert_ne!(opened.footer_error(), "");
    opened.back();
    assert_eq!(opened.footer_error(), "", "it was there to be read");

    opened.ask_again(Question::Mix);
    opened.back();
    let refused = Localized::new("internal_error");
    opened.page.fail_from(Owner::Capture, refused);
    assert_ne!(opened.footer_error(), "");
    opened.click_on(BUTTON, "Modifier : Durée du replay");
    assert_eq!(opened.footer_error(), "");
}

#[test]
fn screens_that_cannot_be_listed_say_why_and_do_not_stop_the_journey() {
    let app = TestApp::with_engine("first-launch-no-list");
    let opened = Opened::on_screens(&app);
    let unread = Err(Localized::new("internal_error"));
    opened.page.capture().believe_listed(unread);
    opened.settle();
    assert!(opened.shows("Erreur interne de PalaClips"));
    opened.click_on(BUTTON, "Continuer");
    opened.work_done();
    assert_eq!(opened.title(), "Enregistrer ton micro ?");
}

#[test]
fn the_checks_are_shown_only_when_one_of_them_fails() {
    let app = TestApp::new("first-launch-checks");
    let opened = Opened::first_launch(&app);
    assert_eq!(opened.step_asked(), OnboardingStep::Loading);
    assert_eq!(opened.title(), "");
    opened.computer_says(Ok(vec![encoder(true, false), encoder(false, true)]), &[]);
    assert_eq!(opened.step_asked(), OnboardingStep::Checks);
    opened.assert_focus(AccessibleRole::Text, "Avant de commencer");
    let lines: Vec<CheckLine> = opened.wizard().get_checks().iter().collect();
    let trouble: Vec<bool> = lines.iter().map(|line| line.trouble).collect();
    assert_eq!(trouble, [false, true, false]);
    assert!(lines[1].said.starts_with("Encodeur vidéo, Aucun encodeur"));
    assert!(!opened.wizard().get_blocked());
    opened.click_on(BUTTON, "Continuer quand même");
    opened.work_done();
    assert_eq!(opened.step_asked(), OnboardingStep::Screen);
    assert_eq!(opened.wizard().get_back(), "", "the checks are over");
}

#[test]
fn going_on_without_a_graphics_encoder_lowers_the_quality() {
    let app = TestApp::with_engine("first-launch-processor");
    let opened = Opened::first_launch(&app);
    opened.computer_says(Ok(vec![encoder(false, true)]), &[]);
    opened.measured_on_a_large_screen();
    opened.wizard().invoke_go_forward();
    // Read before the encoder of the machine is tried.
    let video = opened.page.onboarding().draft().config().video;
    assert_eq!(video.fps, 30);
    assert_eq!(video.resolution, OutputResolution::Height { height: 1080 });
    assert_eq!(opened.step_asked(), OnboardingStep::Screen);
}

#[test]
fn the_screens_are_live_only_while_one_of_them_is_asked_for() {
    let app = TestApp::with_engine("first-launch-previews");
    let opened = Opened::on_screens(&app);
    let two = || Ok(vec![screen("un", true), screen("deux", false)]);
    let live = |listed| {
        opened.page.capture().believe_listed(listed);
        opened.work_done();
        opened.running().len()
    };
    assert_eq!(live(two()), 2);
    opened.forward();
    assert!(opened.running().is_empty());
    opened.back();
    assert_eq!(live(two()), 2);
    opened.click_on(BUTTON, "Passer");
    opened.work_done();
    assert!(opened.running().is_empty());
}

#[test]
fn a_question_with_cards_is_told_as_the_focus_goes_to_one_of_them() {
    let app = TestApp::with_engine("first-launch-told");
    let opened = Opened::on_screens(&app);
    let told = || {
        let heading = opened.item(AccessibleRole::Text, &opened.title());
        let live = heading.accessible_string_property(AccessibleStringProperty::LiveRegion);
        live.unwrap_or_default().to_string()
    };
    let of_the_screens = told();
    opened.forward();
    assert_eq!(opened.step_asked(), OnboardingStep::Answers);
    assert_eq!(told(), "polite");
    assert_ne!(of_the_screens, "polite", "the focus is on it");
}

#[test]
fn no_encoder_at_all_offers_a_diagnostic_and_no_way_on() {
    let app = TestApp::new("first-launch-blocked");
    let opened = Opened::first_launch(&app);
    opened.computer_says(Ok(vec![encoder(true, false), encoder(false, false)]), &[]);
    assert!(opened.wizard().get_blocked());
    assert_eq!(opened.wizard().get_forward(), "");
    opened.item(BUTTON, "Passer la configuration");

    let diagnostic = opened.said(&app, "settings.general.diagnosticExport");
    let help = || GeneralSettings::get(opened.page.ui()).get_diagnostic_help();
    let before = help();
    let export = |to: std::path::PathBuf| {
        PICKED.set(Some(to));
        opened.click_on(BUTTON, &diagnostic);
        opened.work_done();
        opened.footer_error()
    };
    assert_eq!(export(app.dir.to_path_buf()), "");
    assert_ne!(help(), before, "where the file is");
    assert_ne!(export(app.dir.join("absent").join("folder")), "");
    assert_eq!(export(app.dir.to_path_buf()), "");
}

#[test]
fn encoders_that_could_not_be_read_are_not_said_to_be_missing() {
    let app = TestApp::new("first-launch-unread");
    let opened = Opened::first_launch(&app);
    opened.computer_says(Err(Localized::new("internal_error")), &[]);
    assert_eq!(opened.step_asked(), OnboardingStep::Checks);
    assert!(!opened.wizard().get_blocked());
    let line = opened.wizard().get_checks().row_data(1).expect("encoder");
    let missing = opened.said(&app, "onboarding.checks.encoderMissing");
    assert_ne!(line.detail, missing);
    assert_eq!(opened.wizard().get_forward(), "Continuer quand même");
}

#[test]
fn the_keyboard_alone_goes_from_the_screen_to_the_summary_and_back() {
    let app = TestApp::with_engine("first-launch-keyboard");
    let opened = Opened::on_screens(&app);
    opened.assert_focus(AccessibleRole::Text, "Quel écran capturer ?");
    opened.press(Key::Tab);
    opened.assert_focus(BUTTON, "Continuer");
    opened.press(Key::Return);
    opened.work_done();
    let mut titles = Vec::new();
    while opened.step_asked() == OnboardingStep::Answers {
        titles.push(opened.title());
        let shown = opened.wizard();
        let advised = shown.get_answers().row_data(shown.get_tab_stop() as usize);
        opened.assert_focus(BUTTON, &advised.expect("a card").label);
        opened.press(Key::Return);
        opened.answered();
        assert!(titles.len() < 8, "{titles:?}");
    }
    assert_eq!(titles.len(), 7);
    assert_eq!(titles[0], "Enregistrer ton micro ?");
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
    opened.assert_focus(AccessibleRole::Text, "Récapitulatif");
    opened.press(Key::Escape);
    assert_eq!(opened.title(), titles[6]);
    for title in titles[..6].iter().rev() {
        opened.press(Key::Escape);
        assert_eq!(opened.title(), *title);
    }
    opened.press(Key::Escape);
    assert_eq!(opened.step_asked(), OnboardingStep::Screen);
    opened.press(Key::Escape);
    assert_eq!(
        opened.step_asked(),
        OnboardingStep::Screen,
        "nothing before it"
    );
}

#[test]
fn each_question_slides_in_only_when_windows_allows_motion() {
    let app = TestApp::with_engine("first-launch-motion");
    let opened = Opened::at_question(&app, Question::Mix);
    let settled = [true, false].map(|allowed| {
        Motion::get(opened.page.ui()).set_allowed(allowed);
        [Onboarding::invoke_go_forward, Onboarding::invoke_go_back].map(|go| {
            let before = opened.title();
            go(&opened.wizard());
            let arrived = opened.screen.after(0);
            assert_ne!(opened.title(), before);
            let settled = opened.screen.after(1000);
            assert_eq!(settled != arrived, allowed);
            settled
        })
    });
    assert!(settled[0] == settled[1], "it ends in its place");
}

#[test]
fn a_line_of_the_summary_is_answered_again_then_left_for_the_summary() {
    let app = TestApp::with_engine("first-launch-summary");
    let opened = Opened::at_question(&app, Question::Mix);
    opened.back();
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
    let lines = opened.wizard().get_summary();
    assert_eq!(lines.row_count(), 8);
    let last = lines.row_data(7).expect("shortcut");
    assert_eq!(last.said, "Sauvegarder le replay, Alt+F10");
    assert_eq!(last.keys.iter().count(), 2);

    opened.click_on(BUTTON, "Modifier : Durée du replay");
    assert!(opened.wizard().get_backward(), "it comes from where it was");
    assert_eq!(opened.wizard().get_back(), "Retour au récapitulatif");
    opened.click_on(BUTTON, "2 min");
    opened.answered();
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
    assert_eq!(app.core.config().replay.duration_secs, 120);
    let line = opened.wizard().get_summary().row_data(4).expect("duration");
    assert!(
        line.said.starts_with("Durée du replay, 2 min"),
        "{}",
        line.said
    );
}

#[test]
fn the_summary_says_when_the_shortcut_does_not_work_and_leaves_the_voice_out_without_a_microphone()
{
    let app = TestApp::with_engine("first-launch-warned");
    app.shell.take_shortcut("Alt+F10");
    app.core.resume_hotkeys();
    let mut config = app.core.config();
    config.audio.record_microphone = false;
    let saved = app.core.update(|settings| settings.engine = config);
    saved.expect("settings");
    let opened = Opened::at_question(&app, Question::Hotkey);
    opened.back();
    let lines = opened.wizard().get_summary();
    assert_eq!(lines.row_count(), 7);
    let last = lines.row_data(6).expect("shortcut");
    assert!(last.value.starts_with("Alt+F10 est déjà pris"), "{last:?}");
    assert!(last.trouble);
    opened.click_on(BUTTON, "Modifier : Micro");
    assert_eq!(opened.title(), "Enregistrer ton micro ?");
    opened.back();
    opened.click_on(BUTTON, "Modifier : Sauvegarder le replay");
    assert!(opened.title().starts_with("Quel raccourci"));
}

#[test]
fn the_summary_follows_what_is_plugged_in_and_out() {
    let app = TestApp::with_engine("first-launch-summary-plugged");
    let saved = app.core.update(|settings| {
        settings.engine.audio.record_microphone = true;
        settings.engine.audio.microphone_device_id = Some("desk".into());
    });
    saved.expect("settings");
    let opened = Opened::first_launch(&app);
    let both = || {
        vec![
            device("front", "Micro façade"),
            device("desk", "Micro bureau"),
        ]
    };
    opened.computer_hears(Ok(vec![encoder(true, true)]), Ok(both()));
    let microphone = || opened.wizard().get_summary().row_data(1).expect("line");
    opened.plug(Ok(vec![device("front", "Micro façade")]));
    opened.ask_again(Question::Mix);
    opened.back();
    let line = microphone();
    assert!(line.trouble, "unplugged since its question: {line:?}");
    assert_eq!(line.value, "Appareil débranché");
    opened.plug(Ok(both()));
    crate::window::follow_rate(&opened.page, LevelRate::Focused);
    opened.work_done();
    let line = microphone();
    assert!(!line.trouble && line.value == "Micro bureau", "{line:?}");
}

#[test]
fn the_summary_looks_at_the_screens_again() {
    let app = TestApp::with_engine("first-launch-summary-screens");
    let opened = Opened::at_question(&app, Question::Mix);
    let capture = opened.page.capture();
    capture.believe_listed(Ok(vec![screen("un", true)]));
    assert_eq!(capture.targets().len(), 1);
    opened.back();
    assert_eq!(capture.targets(), [], "the ones a test has");
}

#[test]
fn a_kept_folder_that_refuses_is_said_in_the_summary() {
    let app = TestApp::with_engine("first-launch-summary-folder");
    let opened = Opened::at_question(&app, Question::Folder);
    let file = app.dir.join("file");
    std::fs::write(&file, b"").expect("write");
    let mut config = app.core.config();
    config.storage.clips_dir = Some(file);
    let saved = app.core.update(|settings| settings.engine = config);
    saved.expect("settings");
    opened.click_on(BUTTON, "Garder ce dossier");
    opened.answered();
    assert_ne!(opened.footer_error(), "");
    opened.back();
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
    let line = opened.wizard().get_summary().row_data(6).expect("folder");
    assert!(line.trouble, "{line:?}");
    assert!(line.value.ends_with("PalaClips ne peut pas y écrire."));
}

#[test]
fn the_whole_summary_holds_in_the_smallest_window_with_a_shortcut_that_does_not_work() {
    let app = TestApp::with_engine("first-launch-low");
    app.shell.take_shortcut("Alt+F10");
    app.core.resume_hotkeys();
    let opened = Opened::on_screens(&app);
    opened.resize(900, 600);
    for (language, last) in [
        (LanguageSetting::Fr, "Modifier : Sauvegarder le replay"),
        (LanguageSetting::En, "Edit: Save replay"),
        (LanguageSetting::Es, "Cambiar: Guardar la repetición"),
        (LanguageSetting::ZhCn, "修改设置：保存回放的快捷键"),
    ] {
        let saved = app.core.update(|settings| settings.language = language);
        saved.expect("language");
        opened.ask_again(Question::Hotkey);
        opened.back();
        let list = opened.items(AccessibleRole::List);
        assert_eq!(list.len(), 1);
        assert!(is_whole(opened.window(), &list[0]), "{last}");
        assert!(is_whole(opened.window(), &opened.item(BUTTON, last)));
    }
}

#[test]
fn setting_by_hand_ends_on_the_capture_page() {
    let app = TestApp::new("first-launch-by-hand");
    let opened = Opened::at_question(&app, Question::Hotkey);
    opened.back();
    opened.click_on(BUTTON, "Régler à la main");
    opened.work_done();
    assert!(!app.core.onboarding_needed());
    let view = Shell::get(opened.page.ui()).get_view();
    assert_eq!(view, Place::Capture);
    let window = crate::testing::window_of("Jeu", 9);
    let there = vec![screen("un", true), window];
    opened.page.capture().believe_listed(Ok(there));
    opened.work_done();
    let shown = crate::ui::Capture::get(opened.page.ui());
    let cards = (shown.get_monitors(), shown.get_windows());
    assert_eq!((cards.0.row_count(), cards.1.row_count()), (1, 1));
}

#[test]
fn every_screen_is_read_and_reached_in_every_language_and_in_a_small_window() {
    let app = TestApp::with_engine("first-launch-read");
    app.receive(state_changed(EngineState::ReplayArmed));
    let mut opened = Opened::first_launch(&app);
    for language in [
        LanguageSetting::Fr,
        LanguageSetting::En,
        LanguageSetting::Es,
        LanguageSetting::ZhCn,
    ] {
        let saved = app.core.update(|settings| settings.language = language);
        saved.expect("language");
        opened.start_again(&app);
        opened.resize(900, 600);
        opened.computer_says(
            Ok(vec![encoder(false, true)]),
            &["Micro façade", "Micro bureau"],
        );
        let mut seen = 0;
        loop {
            assert_eq!(read_without_a_role(opened.window()), Vec::<String>::new());
            assert!(opened.reach_every_control() >= 2);
            opened.assert_texts_are_whole(language);
            seen += 1;
            if opened.step_asked() == OnboardingStep::Trial {
                break;
            }
            opened.page.onboarding().advance();
            opened.work_done();
        }
        assert_eq!(seen, 11);
    }
}

fn lowered_beside_a_card_of_the_screen(name: &str, known: bool) -> bool {
    use palaclips_engine::config::{AdapterId, AdapterLocation};
    let card = AdapterInfo {
        id: AdapterId {
            vendor: 1,
            device: 2,
            subsystem: 0,
            location: AdapterLocation::Pci([2, 0, 0]),
        },
        name: "Screen card".into(),
        is_default: false,
    };
    let app = TestApp::with_engine(name);
    let on_the_card = EncoderInfo {
        adapter: Some(card.clone()),
        ..encoder(true, true)
    };
    app.use_encoders(vec![on_the_card, encoder(false, true)]);
    app.shell.show_the_screen_with(known.then_some(card));
    let opened = Opened::first_launch(&app);
    crate::window::begin(&opened.page);
    opened.work_done();
    let mut config = EngineConfig::default();
    let state = opened.page.onboarding().state.borrow();
    state.encoders.lower_for_the_processor(&mut config, 1440);
    config.video.fps < EngineConfig::default().video.fps
}

#[test]
fn a_card_that_only_shows_the_screen_keeps_the_full_quality() {
    assert!(!lowered_beside_a_card_of_the_screen(
        "first-launch-card",
        true
    ));
}

#[test]
fn a_card_that_does_not_show_the_screen_leaves_the_video_to_the_processor() {
    assert!(lowered_beside_a_card_of_the_screen(
        "first-launch-no-card",
        false
    ));
}

#[test]
fn the_first_launch_reads_the_card_of_the_screen_captured() {
    let app = TestApp::with_engine("first-launch-other-screen");
    let other = palaclips_engine::config::CaptureTarget::Monitor {
        device_name: "other".into(),
        monitor_path: None,
    };
    app.core
        .update(|settings| settings.engine.capture = other.clone())
        .expect("another screen");
    let opened = Opened::first_launch(&app);
    crate::window::begin(&opened.page);
    opened.work_done();
    assert!(app.shell.screens_read().contains(&other));
}

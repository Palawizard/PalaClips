use std::path::Path;

use palaclips_app_core::hotkeys::{HotkeyAction, Modifiers};
use palaclips_app_core::settings::DiscordPlan;
use palaclips_app_core::view::settings::hotkeys::KeyPress;
use palaclips_engine::config::ReplayStorage;
use palaclips_engine::engine::LevelRate;
use slint::Model;

use super::*;
use crate::dialogs::{PICKED, REFUSED};

impl Opened {
    fn answers(&self) -> Vec<AnswerRow> {
        self.wizard().get_answers().iter().collect()
    }

    fn lit(&self) -> Vec<bool> {
        self.answers().iter().map(|answer| answer.active).collect()
    }

    fn pick_a_folder(&self, picked: Option<&Path>) {
        PICKED.set(picked.map(Into::into));
        self.click_on(BUTTON, "Choisir un autre dossier");
        // The folder is tried first, then saved.
        self.work_done();
        self.answered();
    }
}

#[test]
fn no_answer_is_taken_for_a_screen_that_was_checked() {
    let app = TestApp::new("first-launch-ids");
    let opened = Opened::on_screens(&app);
    let there = vec![screen("un", true), screen("deux", false)];
    opened.page.capture().believe_listed(Ok(there));
    opened.work_done();
    let mut states = LostStates::watched_from(opened.window());
    opened.click_on(BUTTON, "Écran un");
    opened.forward();
    assert!(!opened.shows("Écran un"));
    assert_eq!(states.inherited(opened.window()), Vec::<String>::new());
}

// The screens are not those of the machine: the refusal proves that the choice went to the engine at once.
#[test]
fn a_screen_is_asked_of_the_engine_as_soon_as_it_is_picked() {
    let app = TestApp::with_engine("first-launch-screen");
    let opened = Opened::on_screens(&app);
    let window = crate::testing::window_of("Jeu", 9);
    let there = vec![screen("un", true), screen("deux", false), window];
    opened.page.capture().believe_listed(Ok(there));
    opened.work_done();
    let shown = crate::ui::Capture::get(opened.page.ui());
    let screens = shown.get_monitors().row_count();
    assert_eq!((screens, shown.get_windows().row_count()), (2, 0));
    opened.click_on(BUTTON, "Écran deux");
    opened.work_done();
    assert!(opened.footer_error().contains("deux"));
    assert_eq!(opened.step_asked(), OnboardingStep::Screen);
    assert!(shown.get_monitors().row_data(0).expect("first").selected);
    opened.forward();
    assert_eq!(opened.footer_error(), "", "it was there to be read");
}

#[test]
fn a_refused_screen_is_no_longer_blamed_once_a_choice_goes_well() {
    let app = TestApp::with_engine("first-launch-screen-retry");
    let opened = Opened::on_screens(&app);
    let capture = opened.page.capture();
    capture.believe_listed(Ok(vec![screen("un", true), screen("deux", false)]));
    opened.work_done();
    opened.click_on(BUTTON, "Écran deux");
    opened.work_done();
    assert!(opened.footer_error().contains("deux"));
    capture
        .draft()
        .edit(|config| config.video.capture_cursor = false);
    opened.work_done();
    assert!(!app.core.config().video.capture_cursor);
    assert_eq!(opened.footer_error(), "");
}

#[test]
fn a_screen_picked_while_the_replay_runs_is_not_left_to_be_applied() {
    let app = TestApp::with_engine("first-launch-screen-armed");
    let opened = Opened::on_screens(&app);
    let capture = opened.page.capture();
    capture.believe_listed(Ok(vec![screen("un", true), screen("deux", false)]));
    opened.believe_armed();
    assert!(capture.draft().armed());
    opened.click_on(BUTTON, "Écran deux");
    opened.work_done();
    assert!(opened.footer_error().contains("deux"));
    assert!(capture.draft().pending().is_none());
}

#[test]
fn an_answer_is_kept_at_once_and_seen_lit_before_the_next_question() {
    let app = TestApp::with_engine("first-launch-lit");
    let opened = Opened::at_question(&app, Question::Duration);
    Motion::get(opened.page.ui()).set_allowed(true);
    opened.click_on(BUTTON, "5 min");
    opened.work_done();
    assert_eq!(opened.lit(), [false, false, false, true]);
    let replay = app.core.config().replay;
    assert_eq!(
        (replay.duration_secs, replay.storage),
        (300, ReplayStorage::Disk)
    );
    opened.click_on(BUTTON, "1 min");
    assert_eq!(
        app.core.config().replay.duration_secs,
        300,
        "one answer a question"
    );
    opened.answered();
    assert_eq!(
        opened.step_asked(),
        OnboardingStep::Summary,
        "left from an edit"
    );
}

#[test]
fn a_first_answer_is_seen_lit_before_the_next_question() {
    let app = TestApp::with_engine("first-launch-first-lit");
    let opened = Opened::on_screens(&app);
    Motion::get(opened.page.ui()).set_allowed(true);
    opened.forward();
    assert_eq!(opened.lit(), [false, false]);
    opened.click_on(BUTTON, "Oui");
    opened.work_done();
    assert_eq!(opened.title(), "Enregistrer ton micro ?");
    assert_eq!(opened.lit(), [true, false]);
    opened.answered();
    assert_eq!(opened.lit(), [false, false], "the next question");
}

#[test]
fn only_a_shortcut_that_works_is_shown_as_the_answer_to_change() {
    let app = TestApp::with_engine("first-launch-given-keys");
    app.core.resume_hotkeys();
    let opened = Opened::at_question(&app, Question::Hotkey);
    let given = || -> Vec<bool> {
        let answers = opened.answers().into_iter();
        answers
            .map(|answer| answer.active && answer.description.starts_with("Réponse actuelle. "))
            .collect()
    };
    assert_eq!(given(), [true, false]);
    let other = app
        .core
        .set_hotkey(HotkeyAction::SaveReplay, Some("F8".into()));
    other.expect("free");
    opened.ask_again(Question::Hotkey);
    assert_eq!(given(), [false, true]);
    opened.assert_focus(BUTTON, "Une autre combinaison");
    app.shell.take_shortcut("F8");
    app.core.resume_hotkeys();
    opened.ask_again(Question::Hotkey);
    assert_eq!(given(), [false, false]);
    assert_eq!(opened.lit(), [false, false]);
    opened.assert_focus(BUTTON, "Alt+F10");
}

#[test]
fn a_question_asked_again_shows_the_answer_to_change() {
    let app = TestApp::with_engine("first-launch-given");
    let mut config = app.core.config();
    config.audio.microphone_in_full_mix = false;
    let saved = app.core.update(|settings| settings.engine = config);
    saved.expect("settings");
    let opened = Opened::on_screens(&app);
    opened.forward();
    opened.click_on(BUTTON, "Oui");
    opened.answered();
    assert_eq!(opened.title().split(' ').next(), Some("Mettre"));
    assert_eq!(opened.lit(), [false, false], "not answered yet");
    opened.assert_focus(BUTTON, "Oui");

    opened.ask_again(Question::Voice);
    assert_eq!(opened.lit(), [false, true]);
    opened.assert_focus(BUTTON, "Non");
    let told = &opened.answers()[1].description;
    assert!(told.starts_with("Réponse actuelle. "), "{told}");
    opened.click_on(BUTTON, "Oui");
    assert_eq!(opened.lit(), [true, false]);
}

#[test]
fn going_back_forgets_the_card_that_was_about_to_leave() {
    let app = TestApp::with_engine("first-launch-back");
    let opened = Opened::on_screens(&app);
    Motion::get(opened.page.ui()).set_allowed(true);
    opened.forward();
    opened.click_on(BUTTON, "Non");
    opened.press(Key::Escape);
    opened.answered();
    assert_eq!(opened.step_asked(), OnboardingStep::Screen);
}

#[test]
fn an_answer_that_is_refused_keeps_its_question_and_says_why() {
    let app = TestApp::new("first-launch-refused");
    let opened = Opened::at_question(&app, Question::Duration);
    opened.click_on(BUTTON, "30 s");
    opened.answered();
    assert_eq!(opened.step_asked(), OnboardingStep::Answers);
    assert_eq!(opened.lit(), [false, true, false, false], "still 1 min");
    assert_ne!(opened.footer_error(), "");
    opened.press(Key::Escape);
    assert_eq!(opened.footer_error(), "");
}

#[test]
fn the_arrows_go_from_card_to_card_and_tab_goes_through_them_in_one_step() {
    let app = TestApp::with_engine("first-launch-arrows");
    let opened = Opened::at_question(&app, Question::Duration);
    opened.assert_focus(BUTTON, "1 min");
    opened.press(Key::RightArrow);
    opened.assert_focus(BUTTON, "2 min");
    opened.press(Key::DownArrow);
    opened.press(Key::DownArrow);
    opened.assert_focus(BUTTON, "30 s");
    opened.press(Key::UpArrow);
    opened.assert_focus(BUTTON, "5 min");
    opened.press(Key::Tab);
    opened.assert_focus(BUTTON, "Retour");
    let advised = opened.item(BUTTON, "1 min");
    let told = advised.accessible_string_property(
        slint::private_unstable_api::re_exports::AccessibleStringProperty::Description,
    );
    assert!(told.expect("described").contains("Conseillé"));
}

#[test]
fn a_microphone_is_chosen_under_its_card_when_there_are_several() {
    let app = TestApp::with_engine("first-launch-microphone");
    let opened = Opened::first_launch(&app);
    opened.computer_says(
        Ok(vec![encoder(true, true)]),
        &["Micro façade", "Micro bureau"],
    );
    opened.forward();
    opened.press(Key::Return);
    opened.answered();
    assert_eq!(opened.title(), "Enregistrer ton micro ?");
    let first = &opened.answers()[0];
    assert!(first.expanded && first.active);
    opened.pick("Micro", "Micro bureau");
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!(audio.microphone_device_id.as_deref(), Some("desk"));
    opened.click_on(BUTTON, "Continuer");
    assert!(opened.title().starts_with("Mettre aussi ta voix"));
}

#[test]
fn microphones_that_could_not_be_listed_are_not_said_to_be_missing() {
    let app = TestApp::with_engine("first-launch-deaf");
    let opened = Opened::first_launch(&app);
    let encoders = || Ok(vec![encoder(true, true)]);
    opened.computer_hears(encoders(), Err(Localized::new("internal_error")));
    opened.forward();
    let shown = opened.wizard();
    let none = opened.said(&app, "onboarding.mic.none");
    assert_ne!(shown.get_devices_error(), "");
    assert!(!opened.answers()[0].detail.contains(&none));
    opened.computer_hears(encoders(), Ok(Vec::new()));
    assert_eq!(shown.get_devices_error(), "");
    assert!(opened.answers()[0].detail.contains(&none));
}

#[test]
fn a_microphone_plugged_in_during_its_question_is_offered() {
    let app = TestApp::with_engine("first-launch-plugged");
    let opened = Opened::first_launch(&app);
    opened.computer_says(Ok(vec![encoder(true, true)]), &[]);
    opened.forward();
    let detail = || opened.answers()[0].detail.to_string();
    let none = opened.said(&app, "onboarding.mic.none");
    assert!(detail().contains(&none));
    opened.plug(Ok(vec![device("front", "Micro façade")]));
    assert!(detail().contains(&none), "nobody looked again");
    crate::window::follow_rate(&opened.page, LevelRate::Focused);
    opened.work_done();
    assert!(detail().contains("Micro façade"));
    opened.plug(Ok(vec![device("front", "Micro bureau")]));
    opened.forward();
    opened.back();
    assert!(detail().contains("Micro bureau"));
}

#[test]
fn a_chosen_microphone_that_is_unplugged_is_said_and_another_one_can_be_chosen() {
    let app = TestApp::with_engine("first-launch-unplugged");
    let saved = app.core.update(|settings| {
        settings.engine.audio.record_microphone = true;
        settings.engine.audio.microphone_device_id = Some("usb".into());
    });
    saved.expect("settings");
    let opened = Opened::on_screens(&app);
    opened.forward();
    let missing = opened.said(&app, "settings.audio.missingDevice");
    assert!(opened.answers()[0].detail.contains(&missing));
    opened.click_on(BUTTON, "Oui");
    opened.answered();
    assert!(opened.wizard().get_devices_open());
    let front = opened.page.onboarding().models.devices.place("front");
    opened.wizard().invoke_choose_device(front);
    opened.work_done();
    let audio = app.core.config().audio;
    assert_eq!(audio.microphone_device_id.as_deref(), Some("front"));
    assert!(opened.answers()[0].detail.contains("Micro façade"));
}

#[test]
fn a_microphone_that_is_refused_is_not_left_lit() {
    let app = TestApp::new("first-launch-mic-refused");
    let mut config = app.core.config();
    config.audio.record_microphone = false;
    let saved = app.core.update(|settings| settings.engine = config);
    saved.expect("settings");
    let opened = Opened::first_launch(&app);
    let inputs = ["Micro façade", "Micro bureau"];
    opened.computer_says(Ok(vec![encoder(true, true)]), &inputs);
    opened.forward();
    opened.click_on(BUTTON, "Oui");
    opened.answered();
    assert_eq!(opened.lit(), [false, false]);
    assert!(!opened.wizard().get_devices_open());
    assert_ne!(opened.footer_error(), "");
}

#[test]
fn without_a_microphone_the_voice_is_not_asked_about() {
    let app = TestApp::with_engine("first-launch-silent");
    let opened = Opened::on_screens(&app);
    opened.forward();
    opened.click_on(BUTTON, "Non");
    opened.answered();
    assert!(!app.core.config().audio.record_microphone);
    assert!(opened.title().starts_with("Que mettre dans la piste"));
    assert_eq!(opened.wizard().get_progress(), "3 sur 8");
}

#[test]
fn a_folder_is_picked_and_a_closed_box_changes_nothing() {
    let app = TestApp::with_engine("first-launch-folder");
    let opened = Opened::at_question(&app, Question::Folder);
    opened.pick_a_folder(None);
    assert_eq!(opened.title(), "Où ranger les clips ?");
    assert_eq!(opened.lit(), [true, false], "the folder in place");
    REFUSED.set(Some(Localized::new("internal_error")));
    opened.pick_a_folder(None);
    assert_ne!(opened.footer_error(), "");
    let folder = app.dir.join("elsewhere");
    opened.pick_a_folder(Some(&folder));
    assert_eq!(app.core.config().storage.clips_dir, Some(folder));
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
}

#[test]
fn a_folder_that_takes_no_file_keeps_its_question_until_another_one_is_picked() {
    let app = TestApp::with_engine("first-launch-locked");
    let file = app.dir.join("locked");
    std::fs::write(&file, b"").expect("write");
    let locked = file.clone();
    let saved = app
        .core
        .update(|settings| settings.engine.storage.clips_dir = Some(locked));
    saved.expect("settings");
    let opened = Opened::at_question(&app, Question::Folder);
    opened.click_on(BUTTON, "Garder ce dossier");
    opened.answered();
    assert_eq!(opened.title(), "Où ranger les clips ?");
    assert_eq!(opened.lit(), [false, false]);
    let told = opened.footer_error();
    assert!(told.contains(&file.display().to_string()), "{told}");
    let advised = |opened: &Opened| -> Vec<bool> {
        let answers = opened.answers().into_iter();
        answers.map(|answer| answer.recommended).collect()
    };
    assert_eq!(advised(&opened), [false, true]);
    opened.pick_a_folder(Some(&file));
    assert_eq!(opened.step_asked(), OnboardingStep::Answers);
    let folder = app.dir.join("elsewhere");
    opened.pick_a_folder(Some(&folder));
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
    assert_eq!(app.core.config().storage.clips_dir, Some(folder));
    opened.click_on(BUTTON, "Modifier : Dossier des clips");
    assert_eq!(advised(&opened), [true, false]);
}

#[test]
fn a_folder_refused_at_the_start_stays_so_until_another_one_is_kept() {
    let app = TestApp::new("first-launch-denied");
    let opened = Opened::on_screens(&app);
    let denied = FirstLaunchChecks {
        clips_dir_problem: Some("denied".into()),
        ..computer(true)
    };
    let page = opened.page.onboarding();
    page.read(Ok(denied), Ok(vec![encoder(true, true)]), Ok(Vec::new()));
    page.state.borrow_mut().journey.edit(Question::Folder);
    page.arrive();
    opened.work_done();
    let advised = || -> Vec<bool> {
        let answers = opened.answers().into_iter();
        answers.map(|answer| answer.recommended).collect()
    };
    assert_eq!(advised(), [false, true]);
    // Without an engine, nothing is kept.
    opened.pick_a_folder(Some(&app.dir.join("elsewhere")));
    assert_ne!(opened.footer_error(), "");
    assert_eq!(advised(), [false, true]);
}

#[test]
fn a_folder_picked_once_its_question_was_left_is_dropped() {
    let app = TestApp::with_engine("first-launch-late-box");
    let opened = Opened::at_question(&app, Question::Folder);
    let before = app.core.config().storage.clips_dir;
    opened.back();
    let arrivals = opened.wizard().get_arrivals();
    let page = opened.page.onboarding();
    page.folder_picked(1, Some(app.dir.join("elsewhere")));
    opened.answered();
    assert_eq!(app.core.config().storage.clips_dir, before);
    assert_eq!(opened.wizard().get_arrivals(), arrivals);
}

#[test]
fn each_duration_shows_what_it_weighs_once_the_screen_is_measured() {
    let app = TestApp::with_engine("first-launch-weights");
    let opened = Opened::at_question(&app, Question::Duration);
    opened.measured_on_a_large_screen();
    let answers = opened.answers();
    assert_eq!(answers.len(), 4);
    let weighed = |answer: &AnswerRow| answer.detail.starts_with("Environ ");
    assert!(answers.iter().all(weighed), "{answers:?}");
}

#[test]
fn a_folder_answer_that_comes_after_its_question_was_left_is_dropped() {
    let app = TestApp::with_engine("first-launch-late-folder");
    let opened = Opened::at_question(&app, Question::Folder);
    let before = app.core.config().storage.clips_dir;
    let folder = app.dir.join("elsewhere");
    PICKED.set(Some(folder));
    opened.wizard().invoke_pick(1);
    opened.wizard().invoke_go_back();
    let arrivals = opened.wizard().get_arrivals();
    opened.answered();
    assert_eq!(app.core.config().storage.clips_dir, before);
    assert_eq!(opened.wizard().get_arrivals(), arrivals);
}

#[test]
fn a_shortcut_taken_by_another_app_asks_for_another_one() {
    let app = TestApp::with_engine("first-launch-taken");
    app.shell.take_shortcut("Alt+F10");
    let saved = app
        .core
        .hotkeys()
        .with(HotkeyAction::SaveReplay, Some("F8".into()));
    app.core.set_hotkeys(&saved).expect("shortcut");
    let opened = Opened::at_question(&app, Question::Hotkey);
    opened.click_on(BUTTON, "Alt+F10");
    opened.answered();
    assert_eq!(app.core.hotkeys().save_replay.as_deref(), Some("F8"));
    let shown = opened.wizard();
    assert!(shown.get_keys_open());
    assert_eq!(opened.lit(), [false, true]);
    assert!(opened.shows("Alt+F10 déjà pris par une autre application"));
    opened.assert_focus(BUTTON, "Sauvegarder le replay");
    opened.click_on(BUTTON, "Alt+F10");
    opened.answered();
    opened.assert_focus(BUTTON, "Sauvegarder le replay");

    opened.click_on(BUTTON, "Sauvegarder le replay");
    let press = KeyPress {
        held: Modifiers {
            ctrl: true,
            shift: true,
            alt: false,
            windows: false,
        },
        code: "KeyS".into(),
        repeated: false,
    };
    assert!(opened.page.settings().hotkeys().takes(&press));
    opened.page.refresh();
    opened.settle();
    assert_eq!(
        app.core.hotkeys().save_replay.as_deref(),
        Some("Ctrl+Shift+S")
    );
    assert!(!opened.shows("Alt+F10 déjà pris par une autre application"));
    opened.click_on(BUTTON, "Continuer");
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
}

#[test]
fn the_discord_plan_is_asked_once_and_the_summary_tells_it() {
    let app = TestApp::with_engine("first-launch-discord");
    let opened = Opened::at_question(&app, Question::Discord);
    assert_eq!(opened.title(), "As-tu Discord Nitro ?");
    assert_eq!(opened.lit(), [true, false, false], "without Nitro at first");
    for (card, plan, told) in [
        (1, DiscordPlan::NitroBasic, "Nitro Basic"),
        (2, DiscordPlan::Nitro, "Nitro"),
        (0, DiscordPlan::Free, "Sans Nitro"),
    ] {
        opened.wizard().invoke_pick(card);
        opened.answered();
        assert_eq!(opened.step_asked(), OnboardingStep::Summary);
        assert_eq!(app.core.discord_plan(), plan);
        let lines = opened.wizard().get_summary();
        let line = lines.iter().find(|line| line.label == "Abonnement Discord");
        assert_eq!(line.expect("line").value, told);
        opened.ask_again(Question::Discord);
    }
}

#[test]
fn a_discord_plan_that_cannot_be_saved_keeps_its_question_and_says_why() {
    let app = TestApp::with_engine("first-launch-discord-stuck");
    let opened = Opened::at_question(&app, Question::Discord);
    let blocked = app.dir.join("settings.json.tmp");
    std::fs::create_dir(&blocked).expect("block the writing");
    opened.wizard().invoke_pick(2);
    opened.answered();
    assert_eq!(opened.title(), "As-tu Discord Nitro ?");
    assert_ne!(opened.footer_error(), "");
    assert_eq!(opened.lit(), [true, false, false]);
    assert_eq!(app.core.discord_plan(), DiscordPlan::Free);
}

#[test]
fn the_advised_shortcut_takes_the_place_of_the_one_in_use() {
    let app = TestApp::with_engine("first-launch-advised-keys");
    let other = app
        .core
        .hotkeys()
        .with(HotkeyAction::SaveReplay, Some("F8".into()));
    app.core.set_hotkeys(&other).expect("shortcut");
    let opened = Opened::at_question(&app, Question::Hotkey);
    opened.click_on(BUTTON, "Alt+F10");
    opened.answered();
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
    assert_eq!(app.core.hotkeys().save_replay.as_deref(), Some("Alt+F10"));
    let registered = app.shell.registered();
    assert!(registered.iter().any(|keys| keys == "Alt+F10"));
    assert!(registered.iter().all(|keys| keys != "F8"));
}

#[test]
fn the_advised_shortcut_already_in_place_is_not_kept_when_it_is_taken() {
    let app = TestApp::with_engine("first-launch-dead-keys");
    app.shell.take_shortcut("Alt+F10");
    app.core.resume_hotkeys();
    assert_eq!(app.core.hotkeys().save_replay.as_deref(), Some("Alt+F10"));
    let opened = Opened::at_question(&app, Question::Hotkey);
    opened.click_on(BUTTON, "Alt+F10");
    opened.answered();
    let shown = opened.wizard();
    assert!(shown.get_keys_open());
    assert_eq!(opened.lit(), [false, true]);
    assert!(opened.shows("Déjà pris par une autre application : choisis"));
    assert!(opened.shows("Clique sur le champ"));
}

#[test]
fn the_advised_shortcut_is_not_held_back_by_another_one_that_is_taken() {
    let app = TestApp::with_engine("first-launch-other-taken");
    let hotkeys = app.core.hotkeys();
    let other = hotkeys.toggle_recording.expect("another shortcut");
    app.shell.take_shortcut(&other);
    app.core.resume_hotkeys();
    let opened = Opened::at_question(&app, Question::Hotkey);
    opened.click_on(BUTTON, "Alt+F10");
    opened.answered();
    assert_eq!(opened.step_asked(), OnboardingStep::Summary, "it works");

    let saved = app.core.update(|settings| {
        settings.hotkeys.save_replay = Some("F8".into());
    });
    saved.expect("settings");
    app.core.suspend_hotkeys();
    app.core.resume_hotkeys();
    opened.click_on(BUTTON, "Modifier : Sauvegarder le replay");
    opened.click_on(BUTTON, "Alt+F10");
    opened.answered();
    assert_eq!(opened.footer_error(), "");
    assert_eq!(opened.step_asked(), OnboardingStep::Summary);
    assert_eq!(app.core.hotkeys().save_replay.as_deref(), Some("Alt+F10"));
}

#[test]
fn leaving_a_shortcut_that_is_being_typed_gives_the_others_back() {
    let app = TestApp::with_engine("first-launch-typing");
    app.core.resume_hotkeys();
    let opened = Opened::at_question(&app, Question::Hotkey);
    opened.click_on(BUTTON, "Une autre combinaison");
    opened.click_on(BUTTON, "Sauvegarder le replay");
    assert!(app.shell.registered().is_empty());
    opened.back();
    assert_eq!(app.shell.registered().len(), 3);
}

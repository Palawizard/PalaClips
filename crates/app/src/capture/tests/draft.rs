use super::*;

#[test]
fn a_change_waits_for_apply_while_the_replay_runs() {
    let app = TestApp::with_engine("capture-armed");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let shown = opened.capture_shown();
    let before = app.core.config().video.capture_cursor;
    let cursors = || (shown.get_cursor(), app.core.config().video.capture_cursor);
    assert!(
        shown
            .get_monitors()
            .row_data(0)
            .is_some_and(|card| card.capturing)
    );
    opened.click_on(AccessibleRole::Switch, "Afficher le curseur");
    opened.work_done();
    assert_ne!(opened.footer().get_warning(), "");
    assert_eq!(cursors(), (!before, before));
    opened.click_on(AccessibleRole::Button, "Ne pas appliquer");
    opened.work_done();
    assert_eq!(opened.footer().get_warning(), "");
    assert_eq!(cursors(), (before, before));
    opened.assert_focus(AccessibleRole::Button, "Écran un");
    opened.click_on(AccessibleRole::Switch, "Afficher le curseur");
    opened.click_on(AccessibleRole::Button, "Appliquer");
    opened.work_done();
    assert_eq!(cursors(), (!before, !before));
    assert_eq!(
        [opened.footer().get_warning(), opened.footer().get_error()],
        ["", ""]
    );
    opened.assert_focus(AccessibleRole::Button, "Écran un");
}

#[test]
fn a_page_opened_during_the_replay_holds_its_first_change() {
    let app = TestApp::new("capture-already-armed");
    app.receive(state_changed(EngineState::ReplayArmed));
    let opened = Opened::on_capture(&app, desktop(1));
    let shown = opened.capture_shown();
    let before = app.core.config().video.draw_border;
    opened.click_on(AccessibleRole::Switch, "Bordure jaune de Windows");
    opened.work_done();
    assert_eq!(shown.get_border(), !before);
    assert_eq!(app.core.config().video.draw_border, before);
    assert_ne!(opened.footer().get_warning(), "");
}

#[test]
fn what_waits_is_applied_once_the_replay_stops() {
    let app = TestApp::with_engine("capture-stopped");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    opened.receive(state_changed(EngineState::Idle));
    opened.work_done();
    assert_eq!(app.core.config().video.draw_border, wanted);
    assert_eq!(opened.footer().get_warning(), "");
    assert_eq!(opened.footer().get_notice(), "Réglages appliqués");
    shell.invoke_open_view(Place::Status);
    assert!(!shell.get_leave().open);
    shell.invoke_open_view(Place::Capture);
    opened.settle();
    assert_eq!(
        opened.footer().get_notice(),
        "",
        "it was read before leaving"
    );
}

#[test]
fn an_older_answer_does_not_end_the_wait_for_the_last_save() {
    let app = TestApp::with_engine("capture-leave-late");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    shell.invoke_open_view(Place::Status);
    shell.invoke_apply();
    let older = Save {
        number: 0,
        patch: Default::default(),
        after_disarming: false,
    };
    let answer = Ok(app.core.config());
    opened.page.config_saved(Owner::Capture, &older, answer);
    assert!(shell.get_leave().applying);
    assert_eq!(shell.get_view(), Place::Capture);
    opened.work_done();
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Status);
    assert_eq!(app.core.config().video.draw_border, wanted);
}

#[test]
fn leaving_with_a_waiting_change_asks_and_apply_saves_before_leaving() {
    let app = TestApp::with_engine("capture-leave");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    shell.invoke_open_view(Place::Status);
    assert!(shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Capture);
    shell.invoke_apply();
    assert!(shell.get_leave().applying);
    app.receive(EngineEvent::StateChanged {
        state: EngineState::Recording,
    });
    let question = app.core.quit_question().expect("recording");
    opened.page.ask_to_quit(question);
    assert!(shell.get_leave().applying && !shell.get_quit_asked().open);
    opened.work_done();
    assert_eq!(app.core.config().video.draw_border, wanted);
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Status);
}

#[test]
fn a_window_closed_with_a_waiting_change_saves_it_first() {
    let app = TestApp::with_engine("capture-close");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.believe_armed();
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let wanted = !shown.get_border();
    shown.invoke_set_border(wanted);
    assert!(!opened.page.may_close());
    assert!(shell.get_leave().open);
    shell.invoke_apply();
    assert!(crate::window::page().is_some(), "the save is not over");
    opened.work_done();
    assert_eq!(app.core.config().video.draw_border, wanted);
    assert!(crate::window::page().is_none());
}

#[test]
fn a_window_whose_last_change_is_refused_stays_open() {
    let app = TestApp::new("capture-close-refused");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.arm(&app);
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    shown.invoke_set_border(!shown.get_border());
    assert!(!opened.page.may_close());
    shell.invoke_apply();
    opened.work_done();
    assert!(crate::window::page().is_some());
    assert!(!shell.get_leave().open);
    assert_eq!(
        opened.footer().get_error(),
        "Le moteur PalaClips est arrêté."
    );
    assert!(opened.page.may_close());
}

#[test]
fn a_change_that_cannot_be_applied_keeps_the_page_open_and_says_why() {
    let app = TestApp::new("capture-leave-refused");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.arm(&app);
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    shown.invoke_set_border(!shown.get_border());
    shell.invoke_open_view(Place::Status);
    shell.invoke_apply();
    opened.work_done();
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Capture);
    assert_eq!(
        opened.footer().get_error(),
        "Le moteur PalaClips est arrêté."
    );
    assert_eq!(opened.footer().get_warning(), "");
    shown.invoke_set_cursor(!shown.get_cursor());
    assert_eq!(opened.footer().get_error(), "");
}

#[test]
fn leaving_without_applying_drops_the_change() {
    let app = TestApp::new("capture-leave-discard");
    let opened = Opened::on_capture(&app, desktop(1));
    opened.arm(&app);
    let (shown, shell) = (opened.capture_shown(), Shell::get(opened.page.ui()));
    let before = shown.get_border();
    shown.invoke_set_border(!before);
    shell.invoke_open_view(Place::Status);
    shell.invoke_discard();
    opened.work_done();
    assert_eq!(shell.get_view(), Place::Status);
    assert_eq!(app.core.config().video.draw_border, before);
    shell.invoke_open_view(Place::Capture);
    opened.work_done();
    assert_eq!(shown.get_border(), before);
    assert!(!shell.get_leave().open);
}

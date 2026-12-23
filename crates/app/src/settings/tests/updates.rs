use std::io::{Error, ErrorKind};
use std::sync::{Arc, Mutex, mpsc};

use super::*;
use crate::ui::Updates;
use crate::updates::testing::{Server, VERSION};
use crate::updates::{self, set_in_a_test};

fn updates_row(opened: &Opened) -> crate::ui::UpdateRow {
    Updates::get(opened.page.ui()).get_row()
}

fn done(opened: &Opened, updates: &Arc<updates::Updates>) {
    updates.wait();
    opened.settle();
}

#[test]
fn an_update_is_searched_then_installed_from_the_general_section() {
    let app = TestApp::with_engine("settings-updates");
    let opened = Opened::on_settings(&app, Section::General);
    let (release, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    let server = Server::start();
    let updates = server.updates(
        &app,
        Box::new(move |_| {
            held.lock().expect("held").recv().expect("released");
            Err(Error::from(ErrorKind::NotFound))
        }),
    );
    set_in_a_test(Some(updates.clone()));
    opened.page.settings().refresh();
    opened.settle();
    assert_eq!(updates_row(&opened).notes, "");

    let answers = server.hold();
    opened.click_on(AccessibleRole::Button, "Rechercher");
    assert!(!is_enabled(
        &opened.item(AccessibleRole::Button, "Rechercher")
    ));
    drop(answers);
    done(&opened, &updates);
    let row = updates_row(&opened);
    assert!(row.help.contains("9.1.0"), "{}", row.help);
    assert_eq!(row.notes, "- Galerie");

    opened.click_on(AccessibleRole::Button, "Installer et");
    let installing = opened.item(AccessibleRole::Button, "Installation");
    assert!(!is_enabled(&installing));
    release.send(()).expect("release");
    done(&opened, &updates);
    let again = opened.item(AccessibleRole::Button, "Installer et");
    assert!(is_enabled(&again));
    let error = opened.footer().get_error();
    assert!(error.contains("n'a pas démarré"), "{error}");
    opened.assert_focus(AccessibleRole::Button, "Installer et");
    assert!(app.shell.toasts().is_empty(), "said on the page");
}

#[test]
fn a_failed_search_no_longer_says_that_the_app_is_up_to_date() {
    let app = TestApp::new("settings-updates-failed");
    let opened = Opened::on_settings(&app, Section::General);
    let server = Server::start();
    let mut source = server.source(&app);
    source.current = VERSION;
    let nothing = Box::new(|_: &_| panic!("nothing to install"));
    let updates = updates::Updates::new(&app.core, source, nothing);
    set_in_a_test(Some(updates.clone()));
    opened.page.settings().refresh();
    opened.settle();
    let search = || {
        opened.click_on(AccessibleRole::Button, "Rechercher");
        done(&opened, &updates);
        updates_row(&opened).help
    };
    assert!(search().contains("à jour"));

    server.lose_the_feed();
    let help = search();
    assert!(!help.contains("à jour"), "{help}");
    let error = opened.footer().get_error();
    assert!(error.contains("a renvoyé une erreur"), "{error}");
    let again = opened.item(AccessibleRole::Button, "Rechercher");
    assert!(is_enabled(&again));

    server.find_the_feed();
    assert!(search().contains("à jour"));
}

#[test]
fn an_update_waits_for_the_end_of_a_recording_and_says_it() {
    let app = TestApp::new("settings-updates-recording");
    let opened = Opened::on_settings(&app, Section::General);
    let updates = Server::start().updates(&app, Box::new(|_| panic!("recording")));
    set_in_a_test(Some(updates.clone()));
    updates.check();
    done(&opened, &updates);
    app.receive(state_changed(EngineState::Recording));
    opened.click_on(AccessibleRole::Button, "Installer et");
    let error = opened.footer().get_error();
    assert!(error.contains("enregistrement"), "{error}");
}

#[test]
fn the_notes_of_a_version_leave_every_control_within_reach() {
    let app = TestApp::new("settings-updates-reach");
    let opened = Opened::on_settings(&app, Section::General);
    let updates = Server::start().updates(&app, Box::new(|_| Ok(None)));
    set_in_a_test(Some(updates.clone()));
    updates.check();
    done(&opened, &updates);
    opened.resize(900, 600);
    assert!(opened.reach_every_control() >= 25);
    opened.assert_every_language_fits(&app);
}

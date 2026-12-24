use std::io::{Error, ErrorKind};
use std::sync::atomic::{AtomicUsize, Ordering};

use palaclips_app_core::actions::Action;
use palaclips_app_core::testing::TestApp;
use palaclips_engine::EngineError;
use palaclips_engine::events::EngineState;
use url::Url;

use super::testing::Server;
use super::*;
use crate::testing::state_changed;

mod manifest;

fn never() -> Run {
    Box::new(|_| panic!("nothing should be installed"))
}

fn updates(app: &TestApp, run: Run) -> Arc<Updates> {
    crate::testing::main_thread::open();
    let updates = Server::start().updates(app, run);
    updates.check();
    updates.wait();
    updates
}

fn told(app: &TestApp) -> Vec<(String, String)> {
    let alerts = app.core.status().expect("status").alerts;
    let failed = alerts
        .into_iter()
        .filter(|alert| alert.text.code == "update_failed");
    failed
        .map(|alert| {
            let reason = alert.text.params["detail"]["code"].as_str();
            (alert.text.code.into(), reason.expect("reason").to_owned())
        })
        .collect()
}

fn still_records(app: &TestApp) -> bool {
    !matches!(app.core.run(Action::Save), Err(EngineError::Stopped))
}

#[test]
fn a_new_version_is_found_and_announced_only_once() {
    let app = TestApp::new("updates-found");
    let updates = updates(&app, never());
    updates.check();
    updates.wait();
    let shown = updates.shown();
    assert_eq!(shown.step, Step::Idle);
    assert_eq!(shown.available.expect("available").version, "9.1.0");
    let alerts = app.core.status().expect("status").alerts;
    let codes: Vec<_> = alerts.iter().map(|alert| alert.text.code).collect();
    assert_eq!(codes, ["update_available"]);
}

#[test]
fn the_same_version_or_an_older_one_is_not_offered() {
    let app = TestApp::new("updates-none");
    crate::testing::main_thread::open();
    let server = Server::start();
    for current in [Version::new(9, 1, 0), Version::new(10, 0, 0)] {
        let mut source = server.source(&app);
        source.current = current;
        let updates = Updates::new(&app.core, source, never());
        updates.check();
        updates.wait();
        let shown = updates.shown();
        assert!(shown.checked && shown.available.is_none());
        assert_eq!(updates.install().expect_err("none").code, "update_none");
    }
}

#[test]
fn an_answer_that_is_not_the_one_expected_is_not_told_as_a_lost_connection() {
    let app = TestApp::new("updates-answers");
    let server = Server::start();
    let reason = |feed: Url| {
        let mut source = server.source(&app);
        source.feed = feed;
        let told = source.newer().expect_err("no feed").localized();
        assert_eq!(told.code, "update_failed");
        told.params["detail"]["code"].as_str().map(str::to_owned)
    };
    for path in ["missing", "elsewhere", "endless.json"] {
        let reason = reason(server.url(path));
        assert_eq!(reason.as_deref(), Some("update_server_error"), "{path}");
    }
    let closed = Url::parse("http://127.0.0.1:9/latest.json").expect("url");
    assert_eq!(reason(closed).as_deref(), Some("update_unreachable"));
}

#[test]
fn an_installer_that_does_not_start_leaves_an_app_that_records_and_says_why() {
    type Fails = fn() -> io::Result<Option<i32>>;
    let failures: [(Fails, &str); 2] = [
        (
            || Err(Error::from(ErrorKind::PermissionDenied)),
            "update_not_started",
        ),
        (|| Ok(Some(2)), "update_stopped"),
    ];
    for (index, (fails, reason)) in failures.into_iter().enumerate() {
        let app = TestApp::with_engine(&format!("updates-not-started-{index}"));
        let updates = updates(&app, Box::new(move |_| fails()));
        updates.install().expect("asked");
        updates.wait();
        assert_eq!(app.shell.toasts().len(), 1, "before the one of the save");
        assert!(still_records(&app), "{reason}");
        assert_eq!(updates.shown().step, Step::Idle, "can be asked again");
        assert_eq!(told(&app), [("update_failed".into(), reason.into())]);
    }
}

#[test]
fn an_installer_with_another_signature_is_never_started() {
    let app = TestApp::with_engine("updates-refused");
    crate::testing::main_thread::open();
    let mut source = Server::start().source(&app);
    source.key = Key::official();
    let updates = Updates::new(&app.core, source, never());
    updates.check();
    updates.wait();
    updates.install().expect("asked");
    updates.wait();
    assert!(still_records(&app));
    assert_eq!(
        told(&app),
        [("update_failed".into(), "update_refused".into())]
    );
}

#[test]
fn nothing_is_installed_during_a_recording_even_one_started_meanwhile() {
    let app = TestApp::new("updates-recording");
    let found = updates(&app, never());
    app.receive(state_changed(EngineState::Recording));
    let refused = found.install().expect_err("recording");
    assert_eq!(refused.code, "update_while_recording");
    let release = found.state().release.clone().expect("release");
    let Err(refused) = found.install_now(&release);
    assert_eq!(refused.code, "update_while_recording");
}

#[test]
fn one_installer_runs_at_a_time() {
    let app = TestApp::new("updates-once");
    let started = Arc::new(AtomicUsize::new(0));
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let count = started.clone();
    let run: Run = Box::new(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        held.lock().expect("held").recv().expect("released");
        Ok(None)
    });
    let updates = updates(&app, run);
    updates.install().expect("asked");
    updates.install().expect("ignored");
    updates.check();
    release.send(()).expect("release");
    updates.wait();
    assert_eq!(started.load(Ordering::Relaxed), 1);
}

#[test]
fn the_installer_gets_the_options_of_the_installed_versions() {
    let options = |opens| {
        let command = quietly(Path::new("setup.exe"), opens);
        let options = command.get_args().map(|option| option.to_owned());
        options.collect::<Vec<_>>()
    };
    assert_eq!(options(true), ["/P", "/UPDATE", "/R"]);
    assert_eq!(options(false), ["/P", "/UPDATE"]);
}

use std::cell::{OnceCell, RefCell};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use palaclips_app_core::AppCore;
use palaclips_app_core::notice::Notice;
use palaclips_app_core::tray::{TrayAction, WindowRequest};
use palaclips_engine::events::Localized;
use palaclips_engine::{EngineError, taskbar};
use slint::BackendSelector;

use crate::shell::NativeShell;
use crate::tray::Tray;
use crate::{autostart, shortcuts, updates, window};

thread_local! {
    static CORE: OnceCell<Arc<AppCore>> = const { OnceCell::new() };
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Interface(#[from] slint::PlatformError),
    #[error("{0}")]
    Windows(String),
}

impl StartError {
    pub fn localized(&self) -> Localized {
        let reason = match self {
            Self::Engine(error) => error.localized(),
            Self::Interface(_) | Self::Windows(_) => {
                Localized::new("interface_failed").with("detail", self.to_string())
            }
        };
        Localized::new("app_not_started").with("reason", reason)
    }
}

pub fn run(log_problem: Option<Localized>) -> Result<(), StartError> {
    BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(window::attributes)
        .select()?;
    shortcuts::start(|id| {
        on_main_thread(move || run_hotkey(id));
    })
    .map_err(|error| StartError::Windows(error.to_string()))?;
    let core = AppCore::start(Box::new(NativeShell), log_problem)?;
    CORE.with(|slot| slot.set(core.clone())).ok();
    core.start_library();
    updates::start(&core);
    let ran = present(&core);
    window::close();
    window::wait_for_last_work();
    TRAY.set(None);
    core.shutdown();
    OWED.settle();
    ran
}

fn present(core: &Arc<AppCore>) -> Result<(), StartError> {
    let tray = Tray::new(&core.tray_view()).map_err(StartError::Windows)?;
    TRAY.set(Some(tray));
    if let Err(error) = taskbar::on_theme_change(|| {
        on_main_thread(theme_of_windows_changed);
    }) {
        tracing::warn!(%error, "thème de Windows non suivi");
    }
    let hidden = std::env::args().any(|argument| argument == autostart::ARGUMENT);
    if !hidden {
        window::open(core)?;
    }
    Ok(slint::run_event_loop_until_quit()?)
}

// Windows may kill the process once it has its answer, an installer waits for the app to leave.
pub fn end_session() {
    tracing::info!("fin de la session Windows");
    if let Some(core) = core() {
        core.shutdown();
    }
    // Asked directly, it would be forgotten when the loop has not started yet.
    on_main_thread(quit);
}

#[cfg(test)]
thread_local! {
    pub static QUIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub fn quit() {
    QUIT.set(true);
}

#[cfg(not(test))]
pub fn quit() {
    if let Err(error) = slint::quit_event_loop() {
        tracing::warn!(%error, "fermeture de PalaClips impossible");
    }
}

#[cfg(test)]
pub fn on_main_thread(action: impl FnOnce() + Send + 'static) -> bool {
    crate::testing::main_thread::post(Box::new(action))
}

#[cfg(not(test))]
pub fn on_main_thread(action: impl FnOnce() + Send + 'static) -> bool {
    slint::invoke_from_event_loop(action)
        .inspect_err(
            |error| tracing::debug!(%error, "action reçue hors de la boucle de la fenêtre"),
        )
        .is_ok()
}

type Action = Box<dyn FnOnce() + Send>;

static OWED: Owed = Owed(Mutex::new(VecDeque::new()));

struct Owed(Mutex<VecDeque<Action>>);

impl Owed {
    fn add(&self, action: Action) {
        self.actions().push_back(action);
    }

    fn next(&self) -> Option<Action> {
        self.actions().pop_front()
    }

    fn settle(&self) {
        while let Some(action) = self.next() {
            action();
        }
    }

    fn actions(&self) -> MutexGuard<'_, VecDeque<Action>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
pub fn before_leaving(action: impl FnOnce() + Send + 'static) {
    on_main_thread(action);
}

// For what someone has to be told: done on the way out when the loop stops before its turn.
#[cfg(not(test))]
pub fn before_leaving(action: impl FnOnce() + Send + 'static) {
    OWED.add(Box::new(action));
    on_main_thread(|| {
        if let Some(action) = OWED.next() {
            action();
        }
    });
}

pub fn with_tray(action: impl FnOnce(&Tray)) {
    TRAY.with_borrow(|tray| {
        if let Some(tray) = tray {
            action(tray);
        }
    });
}

pub fn core() -> Option<Arc<AppCore>> {
    CORE.with(|slot| slot.get().cloned())
}

pub fn open_window() {
    if let Some(core) = core()
        && let Err(error) = window::open(&core)
    {
        tracing::warn!(%error, "ouverture de la fenêtre impossible");
        core.tell_without_a_window(&[], &StartError::from(error).localized());
    }
}

pub fn answer(notice: &Notice, wants_a_copy: bool) {
    if wants_a_copy {
        if let (Some(core), Some(copy)) = (core(), &notice.copy) {
            core.copy_noticed(&copy.paths);
        }
        return;
    }
    open_window();
    window::with_page(|page| page.show_noticed(&notice.opens));
}

pub fn run_tray(action: TrayAction) {
    match core().and_then(|core| core.run_tray(action)) {
        Some(WindowRequest::Open) => open_window(),
        Some(WindowRequest::Quit) => ask_to_quit(),
        None => {}
    }
}

fn ask_to_quit() {
    let Some(question) = core().and_then(|core| core.quit_question()) else {
        return quit();
    };
    open_window();
    match window::page() {
        Some(page) => page.ask_to_quit(question),
        // Nobody can be asked: quitting still has to work.
        None => quit(),
    }
}

fn run_hotkey(id: u32) {
    if let Some(core) = core()
        && let Some(shortcut) = shortcuts::registered(id)
    {
        core.run_hotkey(&shortcut);
    }
}

fn theme_of_windows_changed() {
    if let Some(core) = core() {
        with_tray(|tray| tray.refresh_icon(core.tray_view().look));
    }
    window::theme_of_windows_changed();
}

#[cfg(test)]
mod tests {
    use palaclips_app_core::AppEvent;
    use palaclips_app_core::actions::Action;
    use palaclips_app_core::compress::JobState;
    use palaclips_app_core::export::ExportFinished;
    use palaclips_app_core::notice::{CopyButton, Opens};
    use palaclips_app_core::testing::TestApp;
    use palaclips_engine::events::{EngineEvent, EngineState};
    use slint::Global;

    use super::*;
    use crate::page::Page;
    use crate::testing::draw_without_a_screen;
    use crate::ui::{Place, Shell};

    #[test]
    fn an_export_or_a_compression_that_fails_after_the_window_is_told_with_its_clip() {
        let app = TestApp::new("export-after-window");
        let kept = app.core.clone();
        let error = Localized::new("over_target");
        let compressed = app.held_job("Manche.mp4", JobState::Failed { error });
        std::thread::spawn(move || {
            CORE.with(|slot| slot.set(kept)).ok();
            let ended = |id, error| {
                AppEvent::ExportFinished(ExportFinished {
                    id,
                    source: r"C:\Clips\Victoire.mp4".into(),
                    path: None,
                    replaced: false,
                    error: Some(Localized::new(error)),
                    warnings: Vec::new(),
                })
            };
            window::receive(ended(1, "disk_full"));
            window::receive(ended(2, "export_cancelled"));
            window::receive(AppEvent::CompressChanged(compressed));
            window::receive(AppEvent::HotkeysChanged);
        })
        .join()
        .expect("events");
        assert_eq!(app.shell.toasts().len(), 2);
        let alerts = app.core.status().expect("status").alerts;
        let told = alerts.iter().map(|alert| {
            assert_eq!(alert.text.code, "clip_failed");
            let params = &alert.text.params;
            (&params["clip"], &params["reason"]["code"])
        });
        assert_eq!(
            told.collect::<Vec<_>>(),
            [
                (&"Victoire.mp4".into(), &"disk_full".into()),
                (&"Manche.mp4".into(), &"over_target".into()),
            ]
        );
    }

    #[test]
    fn what_ends_after_the_window_is_told_as_done_or_as_incomplete() {
        let app = TestApp::new("done-after-window");
        let kept = app.core.clone();
        let compressed = |warnings| JobState::Done {
            path: r"C:\Clips\small.mp4".into(),
            bytes: 9_800_000,
            attempts: 1,
            warnings,
        };
        let short = Localized::new("export_shorter").with("seconds", 2);
        let whole = app.held_job("Manche.mp4", compressed(Vec::new()));
        let cut = app.held_job("Manche.mp4", compressed(vec![short.clone()]));
        std::thread::spawn(move || {
            CORE.with(|slot| slot.set(kept)).ok();
            let exported = |warnings| {
                AppEvent::ExportFinished(ExportFinished {
                    id: 1,
                    source: r"C:\Clips\Victoire.mp4".into(),
                    path: Some(r"C:\Clips\extrait.mp4".into()),
                    replaced: false,
                    error: None,
                    warnings,
                })
            };
            window::receive(exported(Vec::new()));
            window::receive(exported(vec![short]));
            window::receive(AppEvent::CompressChanged(whole));
            window::receive(AppEvent::CompressChanged(cut));
        })
        .join()
        .expect("events");
        let told = app.shell.toasts().into_iter().map(|(title, _)| title);
        assert_eq!(
            told.collect::<Vec<_>>(),
            [
                "Export terminé",
                "Vidéo incomplète",
                "Compression terminée",
                "Vidéo incomplète",
            ]
        );
        assert_eq!(app.shell.sounds().len(), 2, "one for each failure");
    }

    #[test]
    fn quitting_from_the_tray_asks_only_when_it_stops_something() {
        for (state, asks) in [
            (EngineState::ReplayArmed, false),
            (EngineState::Recording, true),
        ] {
            let app = TestApp::new("tray-quits");
            app.receive(EngineEvent::StateChanged { state });
            let kept = app.core.clone();
            std::thread::spawn(move || {
                CORE.with(|slot| slot.set(kept.clone())).ok();
                let _screen = draw_without_a_screen();
                let page = Page::new(&kept).expect("page");
                window::listen(&page);
                run_tray(TrayAction::Quit);
                assert_eq!(QUIT.take(), !asks, "{state:?}");
                let asked = Shell::get(page.ui()).get_quit_asked().open;
                assert_eq!(asked, asks, "{state:?}");
                window::close();
            })
            .join()
            .expect("tray");
        }
    }

    #[test]
    fn the_tray_and_a_notification_open_the_window_that_is_closed() {
        let app = TestApp::new("tray-quits-closed");
        app.receive(EngineEvent::StateChanged {
            state: EngineState::Recording,
        });
        let kept = app.core.clone();
        std::thread::spawn(move || {
            CORE.with(|slot| slot.set(kept.clone())).ok();
            kept.finish_onboarding().expect("onboarded");
            let _screen = draw_without_a_screen();
            run_tray(TrayAction::Quit);
            let page = window::page().expect("opened to ask");
            assert!(Shell::get(page.ui()).get_quit_asked().open && !QUIT.take());
            window::close();

            answer(&Notice::failure(String::new(), String::new()), false);
            let page = window::page().expect("opened by the click");
            assert_eq!(Shell::get(page.ui()).get_view(), Place::Status);
            window::close();
        })
        .join()
        .expect("opened");
    }

    #[test]
    fn the_copy_button_of_a_notification_copies_without_opening_the_window() {
        let app = TestApp::new("notice-copied");
        let clip = app.clip("copied");
        let notice = Notice {
            copy: Some(CopyButton {
                label: "Copier".into(),
                paths: vec![clip.clone()],
            }),
            ..Notice::failure(String::new(), String::new())
        };
        let kept = app.core.clone();
        std::thread::spawn(move || {
            CORE.with(|slot| slot.set(kept)).ok();
            answer(&notice, true);
            assert!(window::page().is_none());
        })
        .join()
        .expect("answer");
        assert_eq!(app.shell.copied(), [vec![clip]]);
    }

    #[test]
    fn a_click_on_a_notification_opens_what_it_tells_about() {
        let app = TestApp::new("notice-opens");
        let kept = app.core.clone();
        std::thread::spawn(move || {
            CORE.with(|slot| slot.set(kept.clone())).ok();
            kept.finish_onboarding().expect("onboarded");
            let _screen = draw_without_a_screen();
            let page = Page::new(&kept).expect("page");
            window::listen(&page);
            for (opens, place) in [
                (Opens::Compress, Place::Compress),
                (Opens::Status, Place::Status),
            ] {
                let mut notice = Notice::failure(String::new(), String::new());
                notice.opens = opens;
                answer(&notice, false);
                assert_eq!(Shell::get(page.ui()).get_view(), place);
            }
            window::close();
        })
        .join()
        .expect("answer");
    }

    #[test]
    fn what_is_owed_is_done_once_and_in_order_even_when_it_owes_something_else() {
        static OWES: Owed = Owed(Mutex::new(VecDeque::new()));
        let (sender, done) = std::sync::mpsc::channel();
        let tell = |what: &'static str| {
            let sender = sender.clone();
            move || sender.send(what).expect("told")
        };
        let (first, nested, last) = (tell("first"), tell("nested"), tell("last"));
        OWES.add(Box::new(first));
        OWES.add(Box::new(move || OWES.add(Box::new(nested))));
        OWES.add(Box::new(last));
        OWES.next().expect("first")();
        OWES.settle();
        OWES.settle();
        drop(sender);
        assert_eq!(done.iter().collect::<Vec<_>>(), ["first", "last", "nested"]);
    }

    #[test]
    fn the_end_of_the_session_stops_the_engine() {
        let app = TestApp::with_engine("session-end");
        let kept = app.core.clone();
        // In its own thread: the app would otherwise be kept until the end of the tests.
        std::thread::spawn(move || {
            CORE.with(|slot| slot.set(kept)).ok();
            end_session();
        })
        .join()
        .expect("end of the session");
        assert!(matches!(
            app.core.run(Action::Save),
            Err(EngineError::Stopped)
        ));
        app.core.shutdown();
    }
}

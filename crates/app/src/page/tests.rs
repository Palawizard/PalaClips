use palaclips_app_core::compress::JobState;
use palaclips_app_core::export::ExportFinished;
use palaclips_app_core::i18n::text;
use palaclips_app_core::notice::Opens;
use palaclips_app_core::settings::{OnClose, Theme};
use palaclips_app_core::testing::{TestApp, capture_started, listed_clip};
use palaclips_app_core::view::leave_guard::{LeaveText, PendingChange};
use palaclips_app_core::view::navigation::Move;
use palaclips_engine::events::{EngineEvent, EngineState, Severity, TrackKind};
use slint::language::ColorScheme;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::private_unstable_api::re_exports::{AccessibleRole, ItemRc, WindowInner};
use slint::{
    CloseRequestResponse, ComponentHandle, LogicalPosition, Model, ModelRc, Rgb8Pixel,
    SharedString, VecModel,
};

use super::*;
use crate::player::ClipToPlay;
use crate::testing::{
    Opened, Screen, WIDTH, ask_focus, draw_without_a_screen, has_focus, label, read_below, read_in,
    read_without_a_role,
};
use crate::ui::{Levels, Motion};

// A clip already read, as if it had just been asked for.
impl Page {
    pub(crate) fn clip_found(&self, found: Result<ClipToPlay, Localized>) {
        self.clip_found_by(found, Move::Visit);
    }

    pub(crate) fn clip_answered(&self, asked: u64, found: Result<ClipToPlay, Localized>) {
        self.clip_read(asked, Move::Visit, found, String::new());
    }
}

fn page_on_screen(app: &TestApp) -> (Rc<Page>, Screen) {
    app.core.finish_onboarding().expect("onboarded");
    let screen = draw_without_a_screen();
    let page = Page::new(&app.core).expect("page");
    page.ui().show().expect("show");
    (page, screen)
}

fn changed_size(before: &[Rgb8Pixel], after: &[Rgb8Pixel]) -> (usize, usize) {
    let changed = before.iter().zip(after).enumerate();
    let changed = changed.filter(|(_, (before, after))| before != after);
    let (columns, rows): (Vec<_>, Vec<_>) = changed
        .map(|(index, _)| (index % WIDTH as usize, index / WIDTH as usize))
        .unzip();
    let size = |values: &[usize]| match (values.iter().min(), values.iter().max()) {
        (Some(first), Some(last)) => last - first + 1,
        _ => 0,
    };
    (size(&columns), size(&rows))
}

#[test]
fn the_status_page_is_drawn_again_when_it_is_reopened() {
    let app = TestApp::new("page-reopened");
    let (page, _screen) = page_on_screen(&app);
    let (status, shell) = (Status::get(page.ui()), Shell::get(page.ui()));
    let receive = |state| {
        let event = EngineEvent::StateChanged { state };
        app.receive(event.clone());
        page.receive(AppEvent::Engine(event));
        status.get_replay().armed
    };
    assert!(receive(EngineState::ReplayArmed));
    shell.invoke_open_view(Place::Gallery);
    assert!(receive(EngineState::Idle));
    shell.invoke_open_view(Place::Status);
    assert!(!status.get_replay().armed);
}

#[test]
fn a_replay_that_starts_while_the_window_is_made_is_not_missed() {
    let app = TestApp::new("page-listens");
    let (page, _screen) = page_on_screen(&app);
    for (state, armed) in [(EngineState::ReplayArmed, true), (EngineState::Idle, false)] {
        app.receive(EngineEvent::StateChanged { state });
        window::listen(&page);
        let drafts = [page.capture().draft(), page.audio().draft()];
        assert_eq!(drafts.map(PageDraft::armed), [armed; 2]);
    }
    window::forget_in_a_test();
}

#[test]
fn every_link_opens_its_page() {
    let app = TestApp::new("page-links");
    let (page, _screen) = page_on_screen(&app);
    let (status, shell) = (Status::get(page.ui()), Shell::get(page.ui()));
    let capture = Capture::get(page.ui());
    let links: [(&dyn Fn(), Place); 6] = [
        (&|| status.invoke_open_source(), Place::Capture),
        (&|| status.invoke_open_audio(), Place::Audio),
        (&|| status.invoke_open_replay_quality(), Place::Settings),
        (&|| status.invoke_open_recording_quality(), Place::Settings),
        (
            &|| status.invoke_open_fix("monitor_missing".into()),
            Place::Capture,
        ),
        (&|| capture.invoke_open_quality(), Place::Settings),
    ];
    for (open, expected) in links {
        shell.invoke_open_view(Place::Status);
        assert_eq!(shell.get_view(), Place::Status);
        open();
        assert_eq!(shell.get_view(), expected);
    }
}

#[test]
fn the_rail_opens_every_page_under_its_name() {
    let app = TestApp::new("page-rail");
    let (page, _screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    let rows: Vec<RailRow> = shell.get_views().iter().collect();
    assert_eq!(rows.len(), View::ALL.len());
    for (view, row) in View::ALL.into_iter().zip(rows) {
        assert_eq!(
            (row.place, row.name.as_str()),
            (place_of(view), view.name_key())
        );
        shell.invoke_open_view(row.place);
        assert_eq!(page.navigation.borrow().view(), view);
        assert_eq!(shell.get_view(), place_of(view));
        assert_eq!(shell.get_view_name(), view.name_key());
    }
}

#[test]
fn a_clip_opens_or_says_why_it_does_not() {
    let app = TestApp::new("page-clip");
    let (page, _screen) = page_on_screen(&app);
    let (status, shell) = (Status::get(page.ui()), Shell::get(page.ui()));
    page.clip_found(Err(Localized::new("file_missing")));
    assert_ne!(status.get_notice(), "");
    assert_eq!(shell.get_view(), Place::Status);
    status.invoke_open_clip("missing.mp4".into());
    assert_eq!(status.get_notice(), "");
    page.clip_found(Ok(ClipToPlay {
        clip: listed_clip("clip", 0),
        mix: None,
        plays: false,
    }));
    assert_eq!(shell.get_view(), Place::Gallery);
}

#[test]
fn a_clicked_notification_opens_what_it_talks_about() {
    let app = TestApp::with_engine("page-noticed");
    let clip = app.clip("noticed").to_string_lossy().into_owned();
    app.open_library();
    let opened = Opened::at(&app, Place::Audio);
    let shell = Shell::get(opened.page.ui());
    let after = |opens| {
        opened.page.show_noticed(&opens);
        opened.work_done();
        (shell.get_view(), Player::get(opened.page.ui()).get_open())
    };
    assert_eq!(after(Opens::Compress), (Place::Compress, false));
    assert_eq!(after(Opens::Clip(clip)), (Place::Gallery, true));
    assert_eq!(after(Opens::Status), (Place::Status, false));
}

#[test]
fn a_clicked_notification_leaves_the_first_launch_in_place() {
    let app = TestApp::new("page-noticed-first");
    let opened = Opened::first_launch(&app);
    opened.page.show_noticed(&Opens::Compress);
    assert!(opened.page.onboarding().is_open());
    let view = opened.page.navigation.borrow().view();
    assert_eq!(view, View::Status);
}

#[test]
fn a_work_that_ends_while_the_window_is_minimized_is_notified() {
    let app = TestApp::with_engine("page-minimized");
    let clip = app.clip("minimized");
    let _opened = Opened::at(&app, Place::Status);
    let ended = |error: Option<&'static str>| {
        let path = error.is_none().then(|| clip.to_string_lossy().into());
        window::receive(AppEvent::ExportFinished(ExportFinished {
            id: 1,
            source: clip.to_string_lossy().into(),
            path,
            replaced: false,
            error: error.map(Localized::new),
            warnings: Vec::new(),
        }));
        app.shell.toasts().into_iter().map(|told| told.0)
    };
    assert_eq!(ended(None).count(), 0, "in sight");
    window::MINIMIZED.set(true);
    let titles: Vec<String> = ended(None).collect();
    assert_eq!(titles, ["Export terminé"]);
    let titles: Vec<String> = ended(Some("disk_full")).collect();
    assert_eq!(titles, ["Export terminé", "Action impossible"]);
    window::MINIMIZED.set(false);
    window::BEHIND.set(true);
    assert_eq!(ended(None).count(), 2, "a success is seen later");
    assert_eq!(ended(Some("disk_full")).count(), 3);
    window::BEHIND.set(false);
}

#[test]
fn a_second_click_does_not_open_the_played_clip_again() {
    let app = TestApp::new("page-clip-twice");
    let kept = app
        .core
        .update(|settings| settings.player.play_on_click = true);
    kept.expect("settings");
    let (page, _screen) = page_on_screen(&app);
    assert!(Shell::get(page.ui()).get_play_on_click());
    let found = |plays| {
        Ok(ClipToPlay {
            clip: listed_clip("clip", 0),
            mix: None,
            plays,
        })
    };
    page.clip_found(found(true));
    let player = Player::get(page.ui());
    player.set_options_open(true);
    page.clip_found(found(true));
    assert!(player.get_open() && player.get_options_open());
}

#[test]
fn the_window_follows_windows_except_while_a_theme_is_chosen() {
    let app = TestApp::new("page-theme");
    let (page, _screen) = page_on_screen(&app);
    window::listen(&page);
    let palette = crate::ui::Palette::get(page.ui());
    for (theme, light_apps, expected) in [
        (Theme::System, true, ColorScheme::Light),
        (Theme::System, false, ColorScheme::Dark),
        (Theme::Light, false, ColorScheme::Light),
        (Theme::Dark, true, ColorScheme::Dark),
        (Theme::System, true, ColorScheme::Light),
    ] {
        let kept = app.core.update(|settings| settings.theme = theme);
        kept.expect("theme");
        crate::desktop::LIGHT_APPS.set(light_apps);
        window::theme_of_windows_changed();
        assert_eq!(palette.get_color_scheme(), expected, "{theme:?}");
    }
    window::forget_in_a_test();
}

#[test]
fn a_pressed_button_shrinks_only_when_windows_allows_motion() {
    let app = TestApp::new("page-press");
    let (page, screen) = page_on_screen(&app);
    let (position, button) = (LogicalPosition::new(42.0, 90.0), PointerEventButton::Left);
    for allowed in [true, false] {
        Motion::get(page.ui()).set_allowed(allowed);
        screen.send(WindowEvent::PointerMoved { position });
        let rest = screen.after(1000);
        screen.send(WindowEvent::PointerPressed { position, button });
        assert_eq!(screen.after(1000) != rest, allowed);
        screen.send(WindowEvent::PointerReleased { position, button });
        assert!(screen.after(1000) == rest);
    }
}

#[test]
fn a_hovered_button_fades_to_its_new_colors() {
    let app = TestApp::new("page-hover");
    let (_page, screen) = page_on_screen(&app);
    let rest = screen.after(1000);
    let position = LogicalPosition::new(42.0, 150.0);
    screen.send(WindowEvent::PointerMoved { position });
    screen.pass(0);
    let halfway = screen.after(40);
    let settled = screen.after(1000);
    assert!(halfway != rest && halfway != settled && settled != rest);
    screen.send(WindowEvent::PointerExited);
    screen.pass(0);
    assert!(screen.after(1000) == rest);
}

#[test]
fn a_hovered_button_takes_its_new_colors_at_once_without_motion() {
    let app = TestApp::new("page-hover-still");
    let (page, screen) = page_on_screen(&app);
    Motion::get(page.ui()).set_allowed(false);
    let rest = screen.after(1000);
    let position = LogicalPosition::new(42.0, 150.0);
    screen.send(WindowEvent::PointerMoved { position });
    let hovered = screen.after(0);
    assert!(hovered != rest && hovered == screen.after(1000));
}

#[test]
fn a_pressed_small_button_shrinks_on_its_four_sides() {
    let app = TestApp::new("page-small-press");
    let (_page, screen) = page_on_screen(&app);
    let (position, button) = (LogicalPosition::new(790.0, 184.0), PointerEventButton::Left);
    screen.send(WindowEvent::PointerMoved { position });
    screen.pass(0);
    let hovered = screen.after(1000);
    screen.send(WindowEvent::PointerPressed { position, button });
    screen.pass(0);
    let pressed = screen.after(1000);
    let (width, height) = changed_size(&hovered, &pressed);
    assert!(width > 60 && height == 32, "{width} x {height}");
    let row = position.y as usize * WIDTH as usize;
    let middle = row..row + WIDTH as usize;
    let sides = changed_size(&hovered[middle.clone()], &pressed[middle]);
    assert_eq!(sides, (width, 1));
}

#[test]
fn unsaved_changes_keep_the_page_until_a_choice() {
    let app = TestApp::new("page-guard");
    let (page, _screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    shell.invoke_open_view(Place::Gallery);
    let change = PendingChange {
        page: "nav.audio",
        restarts: true,
        recording: false,
    };
    page.leaving.expect_a_change(change);
    shell.invoke_open_view(Place::Status);
    let asked = shell.get_leave();
    let text = LeaveText::new(app.core.language(), &[change]);
    assert!(asked.open && asked.restarts);
    assert_eq!(
        [asked.pages, asked.warning, asked.apply].map(String::from),
        [text.pages, text.warning, text.apply]
    );
    assert_eq!(shell.get_view(), Place::Gallery);
    assert!(!page.may_close());
    shell.invoke_stay();
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Gallery);
    shell.invoke_open_view(Place::Status);
    shell.invoke_discard();
    assert_eq!(shell.get_view(), Place::Status);
}

#[test]
fn every_language_fits_in_the_dialog_that_keeps_the_page() {
    let app = TestApp::new("page-dialog-languages");
    let opened = Opened::at(&app, Place::Gallery);
    opened.resize(900, 600);
    let changes = ["nav.audio", "nav.capture"].map(|page| PendingChange {
        page,
        restarts: true,
        recording: true,
    });
    for change in changes {
        opened.page.leaving.expect_a_change(change);
    }
    let shell = Shell::get(opened.page.ui());
    shell.invoke_open_view(Place::Status);
    assert!(shell.get_leave().open);
    opened.assert_every_language_fits(&app);
}

fn quitting_when_closed(name: &str, state: EngineState) -> TestApp {
    let app = TestApp::new(name);
    app.core
        .update(|settings| settings.on_close = OnClose::Quit)
        .expect("settings");
    app.receive(EngineEvent::StateChanged { state });
    crate::app::QUIT.set(false);
    app
}

fn goes(page: &Rc<Page>) -> bool {
    let answer = crate::window::close_requested(&Rc::downgrade(page));
    matches!(answer, CloseRequestResponse::HideWindow)
}

fn ask(page: &Page) {
    page.ask_to_quit(page.core().quit_question().expect("something to stop"));
}

#[test]
fn the_cross_closes_the_window_or_quits_as_chosen() {
    let app = quitting_when_closed("page-close-quits", EngineState::ReplayArmed);
    let (page, _screen) = page_on_screen(&app);
    assert!(goes(&page));
    assert!(crate::app::QUIT.take());
    assert!(app.shell.toasts().is_empty());

    app.core
        .update(|settings| settings.on_close = OnClose::Stay)
        .expect("settings");
    assert!(goes(&page));
    assert!(!crate::app::QUIT.take());
    assert_eq!(app.shell.toasts().len(), 1);
}

fn closed_with_a_draft(name: &str, on_close: OnClose, state: EngineState) -> (TestApp, bool, bool) {
    let app = quitting_when_closed(name, state);
    app.core
        .update(|settings| settings.on_close = on_close)
        .expect("settings");
    let (page, _screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    page.leaving.expect_a_change(PendingChange {
        page: "nav.audio",
        restarts: true,
        recording: false,
    });
    assert!(!goes(&page));
    assert!(shell.get_leave().open && !shell.get_quit_asked().open);
    assert!(!crate::app::QUIT.get());
    shell.invoke_discard();
    assert!(!shell.get_leave().open);
    let asks = shell.get_quit_asked().open;
    (app, crate::app::QUIT.take(), asks)
}

#[test]
fn a_draft_given_up_by_the_cross_lets_the_app_quit() {
    let (_app, quits, asks) =
        closed_with_a_draft("draft-quits", OnClose::Quit, EngineState::ReplayArmed);
    assert!(quits && !asks);
}

#[test]
fn a_draft_given_up_by_the_cross_leaves_the_question_about_the_recording() {
    let (_app, quits, asks) =
        closed_with_a_draft("draft-asks", OnClose::Quit, EngineState::Recording);
    assert!(!quits && asks);
}

#[test]
fn a_draft_given_up_by_the_cross_keeps_the_app_running_when_it_stays() {
    let (app, quits, asks) =
        closed_with_a_draft("draft-stays", OnClose::Stay, EngineState::Recording);
    assert!(!quits && !asks);
    assert_eq!(app.shell.toasts().len(), 1);
}

#[test]
fn quitting_during_a_recording_is_asked_first() {
    let app = quitting_when_closed("page-quit-asks", EngineState::Recording);
    let (page, screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    assert!(!goes(&page));
    assert!(shell.get_quit_asked().open);
    screen.pass(0);
    screen.send(WindowEvent::KeyPressed {
        text: Key::Escape.into(),
    });
    assert!(!shell.get_quit_asked().open);
    assert!(!crate::app::QUIT.take());

    ask(&page);
    let idle = EngineEvent::StateChanged {
        state: EngineState::Idle,
    };
    app.receive(idle.clone());
    page.receive(AppEvent::Engine(idle));
    assert!(
        !shell.get_quit_asked().open,
        "the recording ended by itself"
    );

    app.receive(EngineEvent::StateChanged {
        state: EngineState::Recording,
    });
    ask(&page);
    shell.invoke_quit();
    assert!(crate::app::QUIT.take());
}

#[test]
fn quitting_during_a_clip_is_asked_until_it_ends() {
    let app = quitting_when_closed("page-quit-clip", EngineState::ReplayArmed);
    let (page, _screen) = page_on_screen(&app);
    let clip = |ends_in_secs| {
        let event = EngineEvent::PostRoll { ends_in_secs };
        app.receive(event.clone());
        page.receive(AppEvent::Engine(event));
    };
    clip(Some(10.0));
    assert!(!goes(&page));
    clip(None);
    assert!(!Shell::get(page.ui()).get_quit_asked().open);
    assert!(goes(&page));
    assert!(crate::app::QUIT.take());
}

#[test]
fn enter_never_quits_unless_the_button_was_reached() {
    let app = quitting_when_closed("page-quit-keys", EngineState::Recording);
    let opened = Opened::at(&app, Place::Gallery);
    let asked = || Shell::get(opened.page.ui()).get_quit_asked().open;
    for (tabs, quits) in [(0, false), (1, true), (2, false)] {
        ask(&opened.page);
        opened.settle();
        for _ in 0..tabs {
            opened.press(Key::Tab);
        }
        opened.press(Key::Return);
        assert_eq!(crate::app::QUIT.take(), quits, "{tabs}");
        assert_eq!(asked(), quits, "{tabs}");
        Shell::get(opened.page.ui()).invoke_stay_open();
        opened.settle();
    }
    for (button, quits) in [("quit.stay", false), ("quit.confirm", true)] {
        ask(&opened.page);
        opened.settle();
        opened.click_on(AccessibleRole::Button, &text(app.core.language(), button));
        assert_eq!(crate::app::QUIT.take(), quits, "{button}");
    }
}

#[test]
fn a_question_about_a_draft_takes_the_place_of_the_one_about_quitting() {
    let app = quitting_when_closed("page-one-question", EngineState::Recording);
    let (page, _screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    ask(&page);
    page.leaving.expect_a_change(PendingChange {
        page: "nav.audio",
        restarts: true,
        recording: false,
    });
    assert!(!goes(&page));
    assert!(shell.get_leave().open && !shell.get_quit_asked().open);
}

#[test]
fn quitting_during_a_compression_is_asked_until_it_ends() {
    let app = quitting_when_closed("page-quit-files", EngineState::Recording);
    let (page, _screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    let job = app.held_job("a.mp4", JobState::Queued);
    assert!(!goes(&page));
    let both = shell.get_quit_asked();
    let armed = EngineEvent::StateChanged {
        state: EngineState::ReplayArmed,
    };
    app.receive(armed.clone());
    page.receive(AppEvent::Engine(armed));
    let files = shell.get_quit_asked();
    assert!(files.open);
    assert_ne!(files.title, both.title);
    let ended = app.move_job(job.id, JobState::Cancelled);
    page.receive(AppEvent::CompressChanged(ended));
    assert!(!shell.get_quit_asked().open);
    assert!(goes(&page));
    assert!(crate::app::QUIT.take());
}

#[test]
fn every_language_fits_in_the_dialog_that_asks_before_quitting() {
    let app = TestApp::new("page-quit-languages");
    let opened = Opened::at(&app, Place::Gallery);
    opened.resize(900, 600);
    app.held_job("a.mp4", JobState::Queued);
    for state in [EngineState::Idle, EngineState::Recording] {
        app.receive(EngineEvent::StateChanged { state });
        ask(&opened.page);
        assert!(Shell::get(opened.page.ui()).get_quit_asked().open);
        opened.assert_every_language_fits(&app);
    }
}

#[test]
fn a_screen_reader_cannot_take_the_keys_away_from_the_dialog() {
    let app = TestApp::new("page-dialog-focus");
    let (page, screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    let alert = EngineEvent::Alert {
        severity: Severity::Warning,
        text: Localized::new("disk_almost_full"),
        message: String::new(),
    };
    app.receive(alert.clone());
    page.receive(AppEvent::Engine(alert));
    screen.pass(1000);
    let window = WindowInner::from_pub(page.ui().window());
    let controls: Vec<ItemRc> = read_below(&ItemRc::new_root(window.component()))
        .into_iter()
        .filter(|item| {
            [AccessibleRole::Button, AccessibleRole::ListItem].contains(&item.accessible_role())
        })
        .collect();
    let lines = controls
        .iter()
        .filter(|item| item.accessible_role() == AccessibleRole::ListItem);
    let read = "the rail, the alert, the buffer and the recording";
    assert_eq!(lines.count(), View::ALL.len() + 3, "{read}");

    let change = PendingChange {
        page: "nav.audio",
        restarts: true,
        recording: false,
    };
    page.leaving.expect_a_change(change);
    for control in &controls {
        assert!(ask_focus(window, control), "before the dialog");
        shell.invoke_open_view(Place::Gallery);
        screen.after(0);
        assert!(shell.get_leave().open);
        assert_eq!(read_without_a_role(window), Vec::<String>::new());
        ask_focus(window, control);
        let below = read_below(&ItemRc::new_root(window.component()));
        let mut in_dialog = below.iter().filter(|item| !controls.contains(item));
        assert!(
            in_dialog
                .any(|item| has_focus(window, item)
                    && item.accessible_role() == AccessibleRole::Button),
            "no button of the dialog has the focus"
        );
        screen.send(WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
        assert!(!shell.get_leave().open, "Escape is lost");
        screen.pass(0);
    }
}

#[test]
fn the_focus_goes_to_the_shown_page_when_the_dialog_closes() {
    let app = TestApp::new("page-dialog-focus-back");
    let (page, screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    let window = WindowInner::from_pub(page.ui().window());
    let focused = || {
        screen.pass(0);
        let read = read_in(window);
        read.iter()
            .find(|item| has_focus(window, item))
            .map(|item| (item.accessible_role(), label(item)))
    };
    let shown = |view| {
        let name = text(app.core.language(), View::name_key(view));
        Some((AccessibleRole::ListItem, name))
    };
    let ask = |leave: &dyn Fn()| {
        page.leaving.expect_a_change(PendingChange {
            page: "nav.audio",
            restarts: true,
            recording: false,
        });
        leave();
        assert!(shell.get_leave().open);
        let role = focused().map(|(role, _)| role);
        assert_eq!(role, Some(AccessibleRole::Button));
    };
    let open_gallery = || shell.invoke_open_view(Place::Gallery);
    ask(&open_gallery);
    screen.send(WindowEvent::KeyPressed {
        text: Key::Escape.into(),
    });
    assert_eq!(focused(), shown(View::Status));
    ask(&open_gallery);
    shell.invoke_discard();
    assert_eq!(focused(), shown(View::Gallery));
    shell.invoke_open_view(Place::Status);
    ask(&|| {
        page.clip_found(Ok(ClipToPlay {
            clip: listed_clip("clip", 0),
            mix: None,
            plays: false,
        }));
    });
    shell.invoke_discard();
    assert!(Player::get(page.ui()).get_open());
    let in_player = focused().expect("a control of the player");
    assert_ne!(Some(in_player), shown(View::Gallery));
}

#[test]
fn a_track_says_its_last_peak_after_a_visit_to_the_gallery() {
    let app = TestApp::new("page-peak-return");
    let (page, screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    let capture = capture_started(&[("Mix", TrackKind::Mix)]);
    app.receive(capture.clone());
    page.receive(AppEvent::Engine(capture));
    let window = WindowInner::from_pub(page.ui().window());
    let track = || {
        screen.pass(1000);
        let mut read = read_in(window)
            .iter()
            .map(label)
            .collect::<Vec<_>>()
            .into_iter();
        read.find(|name| name.starts_with("01 "))
    };
    let peak_is = |peak: &str| {
        let peaks: Vec<SharedString> = vec![peak.into()];
        Levels::get(page.ui()).set_spoken_peaks(ModelRc::new(VecModel::from(peaks)));
    };
    peak_is("-10 dB");
    assert!(track().is_some_and(|name| name.contains("-10 dB")));
    shell.invoke_open_view(Place::Gallery);
    assert_eq!(track(), None);
    peak_is("-20 dB");
    shell.invoke_open_view(Place::Status);
    let name = track().expect("track");
    assert!(name.contains("-20 dB"), "{name}");
}

#[test]
fn the_meters_only_run_on_the_pages_that_show_them() {
    let app = TestApp::new("page-meters");
    let (page, screen) = page_on_screen(&app);
    let shell = Shell::get(page.ui());
    for (place, runs) in [
        (Place::Status, true),
        (Place::Capture, false),
        (Place::Audio, true),
        (Place::Gallery, false),
    ] {
        shell.invoke_open_view(place);
        page.meters().resize(1);
        let levels = vec![0.5];
        page.receive(AppEvent::Engine(EngineEvent::AudioLevels { levels }));
        screen.pass(100);
        assert_eq!(page.meters().is_running(), runs, "{place:?}");
    }
}

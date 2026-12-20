use palaclips_app_core::settings::Theme;
use palaclips_app_core::testing::TestApp;
use palaclips_app_core::view::leave_guard::PendingChange;
use slint::ComponentHandle;
use slint::language::ColorScheme;
use slint::private_unstable_api::re_exports::WindowInner;

use super::*;
use crate::testing::draw_without_a_screen;

fn page(app: &TestApp) -> Rc<Page> {
    draw_without_a_screen();
    let page = Page::new(&app.core).expect("page");
    page.ui().show().expect("show");
    page
}

#[test]
fn every_link_of_the_status_page_opens_its_page() {
    let app = TestApp::new("page-links");
    let page = page(&app);
    let (status, shell) = (Status::get(page.ui()), Shell::get(page.ui()));
    let links: [(&dyn Fn(), Place); 5] = [
        (&|| status.invoke_open_source(), Place::Capture),
        (&|| status.invoke_open_audio(), Place::Audio),
        (&|| status.invoke_open_replay_quality(), Place::Settings),
        (&|| status.invoke_open_recording_quality(), Place::Settings),
        (
            &|| status.invoke_open_fix("monitor_missing".into()),
            Place::Capture,
        ),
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
    let page = page(&app);
    let shell = Shell::get(page.ui());
    for view in View::ALL {
        shell.invoke_open_view(place_of(view));
        assert_eq!(page.navigation.borrow().view(), view);
        assert_eq!(shell.get_view(), place_of(view));
        assert_eq!(shell.get_view_name(), view.name_key());
    }
}

#[test]
fn a_clip_opens_or_says_why_it_does_not() {
    let app = TestApp::new("page-clip");
    let page = page(&app);
    let (status, shell) = (Status::get(page.ui()), Shell::get(page.ui()));
    page.clip_found(Err(Localized::new("file_missing")));
    assert_ne!(status.get_notice(), "");
    assert_eq!(shell.get_view(), Place::Status);
    status.invoke_open_clip("missing.mp4".into());
    assert_eq!(status.get_notice(), "");
    page.clip_found(Ok("clip.mp4".into()));
    assert_eq!(shell.get_view(), Place::Gallery);
}

#[test]
fn the_window_follows_windows_until_a_theme_is_chosen() {
    let app = TestApp::new("page-theme");
    let page = page(&app);
    let ui = page.ui();
    let palette = crate::ui::Palette::get(ui);
    let windows = |scheme| {
        WindowInner::from_pub(ui.window())
            .context()
            .set_color_scheme(scheme);
    };
    window::apply_theme(ui, Theme::System);
    for scheme in [ColorScheme::Dark, ColorScheme::Light, ColorScheme::Dark] {
        windows(scheme);
        assert_eq!(palette.get_color_scheme(), scheme);
    }
    window::apply_theme(ui, Theme::Light);
    assert_eq!(palette.get_color_scheme(), ColorScheme::Light);
}

#[test]
fn unsaved_changes_keep_the_page_until_a_choice() {
    let app = TestApp::new("page-guard");
    let page = page(&app);
    let shell = Shell::get(page.ui());
    shell.invoke_open_view(Place::Gallery);
    let change = PendingChange {
        page: "nav.audio",
        restarts: false,
        recording: false,
    };
    page.guard.borrow_mut().set("audio", change);
    shell.invoke_open_view(Place::Status);
    assert!(shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Gallery);
    assert!(!page.may_close());
    shell.invoke_stay();
    assert!(!shell.get_leave().open);
    assert_eq!(shell.get_view(), Place::Gallery);
    shell.invoke_open_view(Place::Status);
    shell.invoke_discard();
    assert_eq!(shell.get_view(), Place::Status);
}

use std::cell::RefCell;
use std::path::Path;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND,
    GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetMessageW, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, MSG, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    WINEVENT_OUTOFCONTEXT, WM_QUIT, WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};

use crate::config::{CaptureTarget, EngineConfig, GameSettings};
use crate::error::{EngineError, Result};
use crate::games::read_exe_path;
use crate::sources::{exe_name_of, processes};
use crate::steam;

const SHELL_EXES: [&str; 7] = [
    "explorer.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe",
    "lockapp.exe",
    "applicationframehost.exe",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundWindow {
    pub pid: u32,
    pub exe_name: String,
    pub covers_monitor: bool,
    pub has_caption: bool,
    pub overlay: bool,
    pub steam_game: bool,
}

impl ForegroundWindow {
    pub fn is_game(&self) -> bool {
        let fills_the_screen = self.covers_monitor && !self.has_caption;
        (fills_the_screen || self.steam_game)
            && !self.overlay
            && self.pid != std::process::id()
            && !SHELL_EXES
                .iter()
                .any(|shell| self.exe_name.eq_ignore_ascii_case(shell))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CurrentGame {
    fixed: Option<String>,
    last: Option<String>,
    refused: Option<ForegroundWindow>,
    lists: GameSettings,
}

impl CurrentGame {
    pub fn of(config: &EngineConfig) -> Self {
        Self::new(config.audio.game_exe.clone(), &config.capture).with_lists(config.games.clone())
    }

    pub fn new(pinned: Option<String>, target: &CaptureTarget) -> Self {
        let fixed = pinned.or_else(|| match target {
            CaptureTarget::Window { exe_name, .. } => Some(exe_name.clone()),
            _ => None,
        });
        Self {
            fixed,
            ..Self::default()
        }
    }

    pub fn with_lists(self, lists: GameSettings) -> Self {
        Self { lists, ..self }
    }

    pub fn follows_foreground(&self) -> bool {
        self.fixed.is_none()
    }

    pub fn on_foreground(
        &mut self,
        window: &ForegroundWindow,
        is_running: impl Fn(&str) -> bool,
    ) -> bool {
        let replaced = self.recheck(&is_running);
        self.refused = None;
        self.consider(window, is_running) || replaced
    }

    fn consider(
        &mut self,
        window: &ForegroundWindow,
        is_running: impl FnOnce(&str) -> bool,
    ) -> bool {
        let unchanged = self
            .last
            .as_ref()
            .is_some_and(|last| last.eq_ignore_ascii_case(&window.exe_name));
        if !self.follows_foreground() || unchanged || !self.recognizes(window) {
            return false;
        }
        if !self.lists.is_always(&window.exe_name)
            && let Some(last) = &self.last
            && self.lists.is_always(last)
            && is_running(last)
        {
            self.refused = Some(window.clone());
            return false;
        }
        self.last = Some(window.exe_name.clone());
        true
    }

    pub fn recheck(&mut self, is_running: impl FnOnce(&str) -> bool) -> bool {
        self.refused
            .take()
            .is_some_and(|window| self.consider(&window, is_running))
    }

    pub fn is_shown_by(&self, window: &ForegroundWindow) -> bool {
        match &self.fixed {
            Some(exe) => exe.eq_ignore_ascii_case(&window.exe_name),
            None => self.recognizes(window),
        }
    }

    // For an app already seen as the game: the one that was chosen counts even when it is ignored.
    pub fn may_be(&self, exe: &str) -> bool {
        let chosen = self.fixed.as_ref();
        chosen.is_some_and(|fixed| fixed.eq_ignore_ascii_case(exe)) || !self.lists.is_ignored(exe)
    }

    fn recognizes(&self, window: &ForegroundWindow) -> bool {
        if self.lists.is_always(&window.exe_name) {
            return window.pid != std::process::id();
        }
        window.is_game() && !self.lists.is_ignored(&window.exe_name)
    }

    pub fn exe_name(&self) -> Option<&str> {
        self.fixed.as_deref().or(self.last.as_deref())
    }
}

pub fn foreground_window() -> Option<ForegroundWindow> {
    identified(foreground_geometry()?)
}

fn identified(window: ForegroundWindow) -> Option<ForegroundWindow> {
    let pid = window.pid;
    let list = processes()
        .inspect_err(|error| tracing::warn!(pid, %error, "name of the app in front unknown"))
        .ok()?;
    let exe_name = exe_name_of(&list, pid)?.to_owned();
    let path = read_exe_path(pid)
        .inspect_err(|error| {
            tracing::info!(pid, exe_name, %error, "path unreadable, not seen as a steam game");
        })
        .ok();
    Some(named(window, exe_name, path.as_deref()))
}

fn named(window: ForegroundWindow, exe_name: String, path: Option<&Path>) -> ForegroundWindow {
    ForegroundWindow {
        exe_name,
        steam_game: path.is_some_and(steam::is_game),
        ..window
    }
}

fn changed(
    last: Option<&ForegroundWindow>,
    window: ForegroundWindow,
    identify: impl FnOnce(ForegroundWindow) -> Option<ForegroundWindow>,
) -> Option<ForegroundWindow> {
    let Some(last) = last.filter(|last| last.pid == window.pid) else {
        return identify(window);
    };
    let window = ForegroundWindow {
        exe_name: last.exe_name.clone(),
        steam_game: last.steam_game,
        ..window
    };
    (*last != window).then_some(window)
}

fn foreground_geometry() -> Option<ForegroundWindow> {
    let mut pid = 0;
    let mut rect = RECT::default();
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: read-only queries on the current foreground window; every out pointer is a local.
    let (style, ex_style) = unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        GetWindowThreadProcessId(window, Some(&mut pid));
        GetWindowRect(window, &mut rect).ok()?;
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(screen, &mut monitor).as_bool() {
            return None;
        }
        (
            GetWindowLongW(window, GWL_STYLE) as u32,
            GetWindowLongW(window, GWL_EXSTYLE) as u32,
        )
    };
    if pid == 0 {
        return None;
    }
    let screen = monitor.rcMonitor;
    Some(ForegroundWindow {
        pid,
        exe_name: String::new(),
        covers_monitor: rect.left <= screen.left
            && rect.top <= screen.top
            && rect.right >= screen.right
            && rect.bottom >= screen.bottom,
        has_caption: style & WS_CAPTION.0 == WS_CAPTION.0,
        overlay: is_overlay(ex_style),
        steam_game: false,
    })
}

fn is_overlay(ex_style: u32) -> bool {
    ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 != 0
}

pub struct ForegroundWatch {
    thread_id: u32,
    complete: bool,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for ForegroundWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForegroundWatch")
            .field("thread_id", &self.thread_id)
            .finish_non_exhaustive()
    }
}

struct WatchState {
    on_change: Box<dyn FnMut(ForegroundWindow)>,
    last: Option<ForegroundWindow>,
}

thread_local! {
    static WATCH: RefCell<Option<WatchState>> = const { RefCell::new(None) };
}

impl ForegroundWatch {
    pub fn start(on_change: impl FnMut(ForegroundWindow) + Send + 'static) -> Result<Self> {
        let (ready_tx, ready) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("palaclips-foreground".into())
            .spawn(move || {
                let mut message = MSG::default();
                // SAFETY: per-thread DPI awareness and message queue, for this watcher thread only.
                let thread_id = unsafe {
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                    let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                    GetCurrentThreadId()
                };
                WATCH.with_borrow_mut(|state| {
                    *state = Some(WatchState {
                        on_change: Box::new(on_change),
                        last: None,
                    })
                });
                // SAFETY: out-of-context hooks delivered to this thread's message loop, removed below.
                let hooks =
                    [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_LOCATIONCHANGE].map(|event| unsafe {
                        SetWinEventHook(
                            event,
                            event,
                            None,
                            Some(on_win_event),
                            0,
                            0,
                            WINEVENT_OUTOFCONTEXT,
                        )
                    });
                let complete = !hooks.iter().any(HWINEVENTHOOK::is_invalid);
                if !complete {
                    tracing::warn!(
                        "foreground tracking is incomplete: a game change may be missed"
                    );
                }
                report_foreground();
                ready_tx.send((thread_id, complete)).ok();
                // SAFETY: standard message loop on the thread that owns the hooks.
                unsafe {
                    while GetMessageW(&mut message, None, 0, 0).as_bool() {
                        DispatchMessageW(&message);
                    }
                    for hook in hooks {
                        let _ = UnhookWinEvent(hook);
                    }
                }
                WATCH.with_borrow_mut(Option::take);
            })?;
        let (thread_id, complete) = ready
            .recv()
            .map_err(|_| EngineError::Audio("the foreground could not be followed".into()))?;
        Ok(Self {
            thread_id,
            complete,
            thread: Some(thread),
        })
    }
}

impl ForegroundWatch {
    // False when Windows refused a hook: some windows come to the front without a word.
    pub fn sees_every_window(&self) -> bool {
        self.complete
    }
}

impl Drop for ForegroundWatch {
    fn drop(&mut self) {
        // SAFETY: the watcher thread created its message queue before publishing its id.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }.ok();
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_OBJECT_LOCATIONCHANGE
        && (object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || !is_foreground(window))
    {
        return;
    }
    report_foreground();
}

fn is_foreground(window: HWND) -> bool {
    // SAFETY: GetForegroundWindow has no preconditions.
    window == unsafe { GetForegroundWindow() }
}

fn report_foreground() {
    let Some(window) = foreground_geometry() else {
        return;
    };
    WATCH.with_borrow_mut(|state| {
        let Some(state) = state else { return };
        let Some(window) = changed(state.last.as_ref(), window, identified) else {
            return;
        };
        state.last = Some(window.clone());
        (state.on_change)(window);
    });
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        WINDOW_EX_STYLE, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOPMOST,
    };

    use super::*;

    fn window(exe_name: &str, covers_monitor: bool, has_caption: bool) -> ForegroundWindow {
        ForegroundWindow {
            pid: 4242,
            exe_name: exe_name.into(),
            covers_monitor,
            has_caption,
            overlay: false,
            steam_game: false,
        }
    }

    fn running(_: &str) -> bool {
        true
    }

    fn monitor_capture() -> CurrentGame {
        CurrentGame::new(None, &CaptureTarget::PrimaryMonitor)
    }

    fn window_capture(exe_name: &str) -> CaptureTarget {
        CaptureTarget::Window {
            exe_name: exe_name.into(),
            title_hint: None,
        }
    }

    #[test]
    fn fullscreen_and_borderless_windows_become_the_game() {
        let mut game = monitor_capture();
        assert!(game.on_foreground(
            &window("FortniteClient-Win64-Shipping.exe", true, false),
            running
        ));
        assert_eq!(game.exe_name(), Some("FortniteClient-Win64-Shipping.exe"));
        assert!(game.on_foreground(&window("cs2.exe", true, false), running));
        assert_eq!(game.exe_name(), Some("cs2.exe"));
    }

    #[test]
    fn alt_tab_to_a_windowed_or_maximized_app_keeps_the_game() {
        let mut game = monitor_capture();
        game.on_foreground(&window("cs2.exe", true, false), running);
        assert!(!game.on_foreground(&window("Discord.exe", false, true), running));
        assert!(!game.on_foreground(&window("chrome.exe", true, true), running));
        assert!(!game.on_foreground(&window("WindowsTerminal.exe", false, true), running));
        assert_eq!(game.exe_name(), Some("cs2.exe"));
    }

    #[test]
    fn a_windowed_app_is_never_the_game() {
        let mut game = monitor_capture();
        assert!(!game.on_foreground(&window("Discord.exe", false, true), running));
        assert!(!game.on_foreground(&window("popup.exe", false, false), running));
        assert_eq!(game.exe_name(), None);
    }

    #[test]
    fn desktop_shell_and_palaclips_never_become_the_game() {
        let mut game = monitor_capture();
        assert!(!game.on_foreground(&window("explorer.exe", true, false), running));
        assert!(!game.on_foreground(&window("SearchHost.exe", true, false), running));
        let own = ForegroundWindow {
            pid: std::process::id(),
            ..window("palaclips.exe", true, false)
        };
        assert!(!game.on_foreground(&own, running));
        assert!(!with_lists(&["palaclips.exe"], &[]).on_foreground(&own, running));
        assert_eq!(game.exe_name(), None);
    }

    #[test]
    fn the_same_game_in_another_case_is_not_a_change() {
        let mut game = monitor_capture();
        game.on_foreground(&window("cs2.exe", true, false), running);
        assert!(!game.on_foreground(&window("CS2.EXE", true, false), running));
    }

    #[test]
    fn a_window_capture_follows_the_captured_app() {
        let mut game = CurrentGame::new(None, &window_capture("Minecraft.Windows.exe"));
        assert!(!game.follows_foreground());
        assert!(!game.on_foreground(&window("cs2.exe", true, false), running));
        assert_eq!(game.exe_name(), Some("Minecraft.Windows.exe"));
    }

    #[test]
    fn a_pinned_process_wins_over_everything() {
        let target = window_capture("Minecraft.Windows.exe");
        let mut game = CurrentGame::new(Some("javaw.exe".into()), &target);
        assert!(!game.on_foreground(&window("cs2.exe", true, false), running));
        assert_eq!(game.exe_name(), Some("javaw.exe"));
        let pinned = CurrentGame::new(Some("javaw.exe".into()), &CaptureTarget::PrimaryMonitor);
        assert_eq!(pinned.exe_name(), Some("javaw.exe"));
    }

    const DELTA_FORCE: &str = "DeltaForceClient-Win64-Shipping.exe";

    fn with_lists(always: &[&str], ignored: &[&str]) -> CurrentGame {
        monitor_capture().with_lists(GameSettings {
            always: always.iter().map(|exe| exe.to_string()).collect(),
            ignored: ignored.iter().map(|exe| exe.to_string()).collect(),
        })
    }

    #[test]
    fn an_ignored_app_never_takes_the_place_of_the_game() {
        let mut game = with_lists(&[], &["tools3000.exe"]);
        assert!(!game.on_foreground(&window("Tools3000.exe", true, false), running));
        assert_eq!(game.exe_name(), None);
        game.on_foreground(&window(DELTA_FORCE, true, false), running);
        assert!(!game.on_foreground(&window("Tools3000.exe", true, false), running));
        assert_eq!(game.exe_name(), Some(DELTA_FORCE));
    }

    #[test]
    fn a_listed_game_is_recognized_in_any_window() {
        let mut game = with_lists(&["deltaforceclient-win64-shipping.exe"], &[]);
        assert!(game.on_foreground(&window(DELTA_FORCE, false, true), running));
        assert_eq!(game.exe_name(), Some(DELTA_FORCE));
    }

    #[test]
    fn a_listed_game_keeps_its_place_while_it_runs() {
        let mut game = with_lists(&[DELTA_FORCE, "cs2.exe"], &[]);
        game.on_foreground(&window(DELTA_FORCE, true, false), running);
        let tool = window("Tools3000.exe", true, false);
        assert!(!game.on_foreground(&tool, |exe| exe == DELTA_FORCE));
        assert_eq!(game.exe_name(), Some(DELTA_FORCE));
        assert!(game.on_foreground(&window("cs2.exe", true, false), running));
        assert!(game.on_foreground(&tool, |exe| exe != "cs2.exe"));
        assert_eq!(game.exe_name(), Some("Tools3000.exe"));
    }

    #[test]
    fn the_app_in_front_becomes_the_game_once_the_listed_game_is_closed() {
        let mut game = with_lists(&[DELTA_FORCE], &[]);
        game.on_foreground(&window(DELTA_FORCE, true, false), running);
        let next = window("cs2.exe", true, false);
        assert!(!game.on_foreground(&next, running));
        assert!(!game.recheck(running));
        assert_eq!(game.exe_name(), Some(DELTA_FORCE));
        assert!(game.recheck(|_| false));
        assert_eq!(game.exe_name(), Some("cs2.exe"));
        assert!(!game.recheck(|_| false));
    }

    #[test]
    fn an_app_no_longer_in_front_does_not_replace_the_closed_game() {
        let mut game = with_lists(&[DELTA_FORCE], &[]);
        game.on_foreground(&window(DELTA_FORCE, true, false), running);
        game.on_foreground(&window("cs2.exe", true, false), running);
        game.on_foreground(&window("explorer.exe", true, false), running);
        assert!(!game.recheck(|_| false));
        assert_eq!(game.exe_name(), Some(DELTA_FORCE));
    }

    #[test]
    fn the_clip_name_follows_the_game_track_when_another_window_comes_first() {
        for front in ["palaclips.exe", "Discord.exe", "explorer.exe"] {
            let mut track = with_lists(&[DELTA_FORCE], &[]);
            track.on_foreground(&window(DELTA_FORCE, true, false), running);
            track.on_foreground(&window("cs2.exe", true, false), running);
            let mut clip_name = track.clone();
            assert!(track.recheck(|_| false));
            let front = window(front, false, true);
            assert!(!track.on_foreground(&front, |_| false));
            assert!(clip_name.on_foreground(&front, |_| false));
            assert_eq!(clip_name.exe_name(), Some("cs2.exe"));
            assert_eq!(clip_name.exe_name(), track.exe_name());
        }
    }

    #[test]
    fn a_fullscreen_overlay_is_not_a_game_unless_listed() {
        let overlay = ForegroundWindow {
            overlay: true,
            ..window("Tools3000.exe", true, false)
        };
        let mut game = monitor_capture();
        assert!(!game.on_foreground(&overlay, running));
        assert!(with_lists(&["Tools3000.exe"], &[]).on_foreground(&overlay, running));
    }

    #[test]
    fn a_steam_game_is_recognized_in_a_window_unless_ignored() {
        let steam = |exe: &str| ForegroundWindow {
            steam_game: true,
            ..window(exe, false, true)
        };
        let mut game = monitor_capture();
        assert!(game.on_foreground(&steam("Celeste.exe"), running));
        assert_eq!(game.exe_name(), Some("Celeste.exe"));
        assert!(!game.on_foreground(&window("Discord.exe", false, true), running));
        assert_eq!(game.exe_name(), Some("Celeste.exe"));
        assert!(!with_lists(&[], &["celeste.exe"]).on_foreground(&steam("Celeste.exe"), running));
        let splash = ForegroundWindow {
            overlay: true,
            ..steam("Celeste.exe")
        };
        assert!(!monitor_capture().on_foreground(&splash, running));
        let mut listed = with_lists(&[DELTA_FORCE], &[]);
        listed.on_foreground(&window(DELTA_FORCE, true, false), running);
        assert!(!listed.on_foreground(&steam("Celeste.exe"), running));
    }

    #[test]
    fn the_path_of_the_program_tells_a_steam_game() {
        let unnamed = |covers, caption| window("", covers, caption);
        let celeste = Path::new(r"D:\SteamLibrary\steamapps\common\Celeste\Celeste.exe");
        let found = named(unnamed(false, true), "Celeste.exe".into(), Some(celeste));
        assert!(found.steam_game && found.is_game());
        assert_eq!(found.exe_name, "Celeste.exe");
        let discord = Path::new(r"C:\Apps\Discord\Discord.exe");
        let other = named(unnamed(false, true), "Discord.exe".into(), Some(discord));
        assert!(!other.steam_game && !other.is_game());
        let unreadable = named(unnamed(true, false), "Game.exe".into(), None);
        assert!(!unreadable.steam_game && unreadable.is_game());
        assert_eq!(unreadable.exe_name, "Game.exe");
    }

    #[test]
    fn a_program_is_identified_once_while_it_stays_in_front() {
        let not_asked = |_| -> Option<ForegroundWindow> { panic!("identified again") };
        let splash = ForegroundWindow {
            overlay: true,
            steam_game: true,
            ..window("Celeste.exe", false, true)
        };
        let shown = window("", false, true);
        let opened = changed(Some(&splash), shown.clone(), not_asked).expect("changed");
        assert!(opened.is_game());
        assert_eq!(opened.exe_name, "Celeste.exe");
        assert_eq!(changed(Some(&opened), shown.clone(), not_asked), None);
        let next = ForegroundWindow {
            pid: opened.pid + 1,
            ..shown
        };
        let discord = |window| Some(named(window, "Discord.exe".into(), None));
        let other = changed(Some(&opened), next.clone(), discord).expect("another program");
        assert_eq!(other.exe_name, "Discord.exe");
        assert!(!other.steam_game);
        assert_eq!(changed(Some(&opened), next, |_| None), None);
    }

    #[test]
    fn only_tool_inactive_and_click_through_windows_are_overlays() {
        for style in [WS_EX_TOOLWINDOW, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT] {
            assert!(is_overlay(style.0), "{style:?}");
        }
        for style in [
            WINDOW_EX_STYLE(0),
            WS_EX_TOPMOST,
            WS_EX_APPWINDOW,
            WS_EX_LAYERED,
        ] {
            assert!(!is_overlay(style.0), "{style:?}");
        }
    }

    #[test]
    fn the_lists_do_not_change_a_window_capture() {
        let mut game = CurrentGame::new(None, &window_capture("Minecraft.Windows.exe")).with_lists(
            GameSettings {
                always: vec!["cs2.exe".into()],
                ignored: vec!["Minecraft.Windows.exe".into()],
            },
        );
        assert!(!game.on_foreground(&window("cs2.exe", true, false), running));
        assert_eq!(game.exe_name(), Some("Minecraft.Windows.exe"));
    }
}

use serde::Serialize;
use windows::Win32::Foundation::{HWND, LUID};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::IsIconic;
use windows_capture::monitor::Monitor;
use windows_capture::window::Window;

use super::display::Output;
use crate::config::CaptureTarget;
use crate::encode::AdapterInfo;
use crate::error::{EngineError, MissingTarget, Result};
use crate::events::{EngineEvent, Localized, Severity};
use crate::readable::readable;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TargetInfo {
    Monitor {
        device_name: String,
        monitor_path: Option<String>,
        name: String,
        width: u32,
        height: u32,
        refresh_rate: u32,
        primary: bool,
    },
    Window {
        exe_name: String,
        app_name: String,
        title: String,
        process_id: u32,
        width: i32,
        height: i32,
        minimized: bool,
    },
}

const MIN_WINDOW_WIDTH: i32 = 160;
const MIN_WINDOW_HEIGHT: i32 = 90;

#[derive(Debug, Clone, Copy)]
pub enum ResolvedTarget {
    Monitor(Monitor),
    Window(Window),
}

impl ResolvedTarget {
    pub fn monitor(&self) -> Option<Monitor> {
        match self {
            ResolvedTarget::Monitor(monitor) => Some(*monitor),
            ResolvedTarget::Window(window) => window.monitor(),
        }
    }
}

pub fn current_device_name(
    device_name: &str,
    monitor_path: Option<&str>,
    lookup: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    match monitor_path {
        Some(path) => lookup(path),
        None => Some(device_name.to_owned()),
    }
}

pub fn list_targets() -> Result<Vec<TargetInfo>> {
    let primary = Monitor::primary()
        .and_then(|monitor| monitor.device_name())
        .ok();
    let monitors = Monitor::enumerate().map_err(windows_error)?;
    let windows = Window::enumerate().map_err(windows_error)?;

    let monitor_infos = monitors.into_iter().filter_map(|monitor| {
        let device_name = readable("screen", monitor.device_name())?;
        let what = format!("size of screen {device_name}");
        Some(TargetInfo::Monitor {
            name: monitor.name().unwrap_or_else(|_| device_name.clone()),
            width: readable(&what, monitor.width())?,
            height: readable(&what, monitor.height())?,
            refresh_rate: monitor.refresh_rate().unwrap_or_default(),
            primary: primary.as_deref() == Some(device_name.as_str()),
            monitor_path: super::display::monitor_path(&device_name),
            device_name,
        })
    });
    let window_infos = windows
        .into_iter()
        .filter(|window| !is_cloaked(window))
        .filter_map(|window| {
            let title = window.title().ok().filter(|title| !title.is_empty())?;
            let process_id = window.process_id().ok()?;
            // SAFETY: IsIconic only reads the state of a window handle from EnumWindows.
            let minimized = unsafe { IsIconic(HWND(window.as_raw_hwnd())) }.as_bool();
            let width = window.width().ok()?;
            let height = window.height().ok()?;
            if !minimized && (width < MIN_WINDOW_WIDTH || height < MIN_WINDOW_HEIGHT) {
                return None;
            }
            let path = crate::games::exe_path(process_id)?;
            let exe_name = path.file_name()?.to_string_lossy().into_owned();
            Some(TargetInfo::Window {
                app_name: crate::games::app_name(&path, &exe_name),
                exe_name,
                title,
                process_id,
                width,
                height,
                minimized,
            })
        })
        .filter(|info| !matches!(info, TargetInfo::Window { process_id, .. } if *process_id == std::process::id()));

    Ok(monitor_infos.chain(window_infos).collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayOutput {
    pub name: String,
    pub card: Option<AdapterInfo>,
    pub capturing: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DisplayMap {
    pub screens: Vec<DisplayOutput>,
    pub output: Option<AdapterInfo>,
    pub failure: Option<String>,
}

// Another window of the application may have the saved title: the one captured is followed.
pub fn display_map(
    target: &CaptureTarget,
    captured: Option<ResolvedTarget>,
    same_target: bool,
) -> DisplayMap {
    let output = match captured.filter(|_| same_target) {
        Some(captured) => card_showing(captured),
        None => output_card(target),
    };
    let live = captured.and_then(|captured| captured.monitor()?.device_name().ok());
    let (outputs, unlisted) = match super::display::outputs() {
        Ok(outputs) => (outputs, None),
        Err(reason) => (Vec::new(), Some(reason)),
    };
    let mut unread = None;
    let card = |luid| {
        crate::encode::adapter_by_luid(luid)
            .inspect_err(|error| {
                unread = Some(format!("the card of a screen cannot be read: {error}"))
            })
            .ok()
            .flatten()
    };
    let screens = screens(outputs, live.as_deref(), card);
    DisplayMap {
        screens,
        failure: output.as_ref().err().cloned().or(unlisted).or(unread),
        output: output.ok(),
    }
}

fn screens(
    outputs: Vec<Output>,
    live: Option<&str>,
    mut card: impl FnMut(LUID) -> Option<AdapterInfo>,
) -> Vec<DisplayOutput> {
    let shown = |output: Output| {
        let source = output.source.unwrap_or_default();
        DisplayOutput {
            card: card(output.card),
            capturing: live.is_some_and(|live| live.eq_ignore_ascii_case(&source)),
            name: output.name.unwrap_or(source),
        }
    };
    outputs.into_iter().map(shown).collect()
}

// The card that shows the screen: a game may be drawn by another one.
pub fn output_adapter(target: &CaptureTarget) -> Option<AdapterInfo> {
    output_card(target)
        .inspect_err(|reason| tracing::warn!(reason, "graphics card of the screen unknown"))
        .ok()
}

pub(crate) fn output_card(target: &CaptureTarget) -> std::result::Result<AdapterInfo, String> {
    card_showing(resolve_target(target).map_err(|error| error.to_string())?)
}

fn card_showing(target: ResolvedTarget) -> std::result::Result<AdapterInfo, String> {
    let monitor = target.monitor().ok_or("the target is on no screen")?;
    let name = monitor.device_name().map_err(|error| error.to_string())?;
    let luid = super::display::output_luid(&name)?;
    crate::encode::adapter_by_luid(luid)
        .map_err(|error| format!("the card of {name} cannot be read: {error}"))?
        .ok_or_else(|| format!("{name} is shown by the software card"))
}

pub fn target_size(target: &CaptureTarget) -> Result<(u32, u32)> {
    match resolve_target(target)? {
        ResolvedTarget::Monitor(monitor) => Ok((
            monitor.width().map_err(windows_error)?,
            monitor.height().map_err(windows_error)?,
        )),
        ResolvedTarget::Window(window) => Ok((
            window.width().map_err(windows_error)?.max(1) as u32,
            window.height().map_err(windows_error)?.max(1) as u32,
        )),
    }
}

// Among the windows of an application: the one with the saved title, else the first that has any.
pub fn chosen_window(titles: &[&str], hint: Option<&str>) -> Option<usize> {
    let hint = hint.filter(|hint| !hint.is_empty());
    hint.and_then(|hint| titles.iter().position(|title| title.contains(hint)))
        .or_else(|| titles.iter().position(|title| !title.is_empty()))
        .or_else(|| (!titles.is_empty()).then_some(0))
}

pub fn resolve_target(target: &CaptureTarget) -> Result<ResolvedTarget> {
    match target {
        CaptureTarget::PrimaryMonitor => Monitor::primary()
            .map(ResolvedTarget::Monitor)
            .map_err(|_| EngineError::TargetNotFound(MissingTarget::PrimaryMonitor)),
        CaptureTarget::Monitor {
            device_name,
            monitor_path,
        } => Monitor::enumerate()
            .map_err(windows_error)?
            .into_iter()
            .find(|monitor| {
                monitor.device_name().is_ok_and(|name| {
                    current_device_name(device_name, monitor_path.as_deref(), |path| {
                        super::display::device_name_of(path)
                    })
                    .is_some_and(|wanted| name.eq_ignore_ascii_case(&wanted))
                })
            })
            .map(ResolvedTarget::Monitor)
            .ok_or_else(|| {
                EngineError::TargetNotFound(MissingTarget::Monitor(match monitor_path {
                    Some(path) if device_name.is_empty() => path.clone(),
                    _ => device_name.clone(),
                }))
            }),
        CaptureTarget::Window {
            exe_name: wanted,
            title_hint,
        } => {
            let candidates: Vec<(Window, String)> = Window::enumerate()
                .map_err(windows_error)?
                .into_iter()
                .filter(|window| !is_cloaked(window))
                .filter(|window| {
                    window
                        .process_id()
                        .ok()
                        .and_then(exe_name)
                        .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
                })
                .map(|window| (window, window.title().unwrap_or_default()))
                .collect();
            let titles: Vec<&str> = candidates.iter().map(|(_, title)| title.as_str()).collect();
            chosen_window(&titles, title_hint.as_deref())
                .map(|index| ResolvedTarget::Window(candidates[index].0))
                .ok_or_else(|| EngineError::TargetNotFound(MissingTarget::Window(wanted.clone())))
        }
    }
}

fn is_cloaked(window: &Window) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the HWND comes from EnumWindows and DWM writes exactly size_of::<u32>() bytes into `cloaked`.
    let result = unsafe {
        DwmGetWindowAttribute(
            HWND(window.as_raw_hwnd()),
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    result.is_ok() && cloaked != 0
}

pub fn app_icon(process_id: u32) -> Option<Vec<u8>> {
    super::icon::app_icon_png(&crate::games::exe_path(process_id)?)
}

fn exe_name(process_id: u32) -> Option<String> {
    Some(
        crate::games::exe_path(process_id)?
            .file_name()?
            .to_string_lossy()
            .into_owned(),
    )
}

fn windows_error(error: impl std::fmt::Display) -> EngineError {
    EngineError::Capture(error.to_string())
}

pub(super) fn fallback_alert(title: &str) -> EngineEvent {
    EngineEvent::Alert {
        severity: Severity::Warning,
        text: Localized::new("capture_fallback_monitor").with("title", title),
        message: format!(
            "The window '{title}' can not be captured: PalaClips captures its screen instead."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(source: Option<&str>, name: Option<&str>, card: u32) -> Output {
        Output {
            source: source.map(str::to_owned),
            name: name.map(str::to_owned),
            card: LUID {
                LowPart: card,
                HighPart: 0,
            },
        }
    }

    fn named(luid: LUID) -> Option<AdapterInfo> {
        use crate::config::{AdapterId, AdapterLocation};
        (luid.LowPart != 0).then(|| AdapterInfo {
            id: AdapterId {
                vendor: 1,
                device: luid.LowPart,
                subsystem: 0,
                location: AdapterLocation::Luid([0, luid.LowPart]),
            },
            name: format!("Card {}", luid.LowPart),
            is_default: luid.LowPart == 1,
        })
    }

    #[test]
    fn each_screen_has_its_card_and_only_the_one_captured_is_marked() {
        let (one, two) = (r"\\.\DISPLAY1", r"\\.\DISPLAY2");
        let listed = |live| {
            let outputs = vec![
                output(Some(one), Some("Panel"), 1),
                output(Some(two), None, 2),
                output(None, Some("Unread"), 0),
            ];
            let shown = screens(outputs, live, named).into_iter();
            shown
                .map(|s| (s.name, s.card.map(|card| card.name), s.capturing))
                .collect::<Vec<_>>()
        };
        let expected = |marked: [bool; 3]| {
            let names = [
                ("Panel", Some("Card 1")),
                (two, Some("Card 2")),
                ("Unread", None),
            ];
            let rows = names.into_iter().zip(marked);
            rows.map(|((name, card), marked)| (name.to_owned(), card.map(str::to_owned), marked))
                .collect::<Vec<_>>()
        };
        assert_eq!(listed(Some(one)), expected([true, false, false]));
        assert_eq!(
            listed(Some(r"\\.\display2")),
            expected([false, true, false])
        );
        assert_eq!(listed(None), expected([false; 3]), "nothing is captured");
    }

    #[test]
    fn a_desktop_shown_twice_is_captured_on_both_screens() {
        let source = Some(r"\\.\DISPLAY1");
        let outputs = vec![output(source, Some("A"), 1), output(source, Some("B"), 2)];
        let shown = screens(outputs, source, named);
        assert!(shown.len() == 2 && shown.iter().all(|screen| screen.capturing));
    }

    #[test]
    #[ignore = "requires an extended desktop with displays on different GPUs"]
    fn one_window_follows_the_output_of_each_screen() {
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
            WS_EX_NOACTIVATE, WS_POPUP, WS_VISIBLE,
        };
        use windows::core::w;

        // SAFETY: the test thread owns the STATIC window and moves only this window.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("PalaClips display test"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                480,
                270,
                None,
                None,
                None,
                None,
            )
        }
        .expect("test window");
        let window = ResolvedTarget::Window(Window::from_raw_hwnd(hwnd.0));
        let mut cards = Vec::new();
        for monitor in Monitor::enumerate().expect("screens") {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: monitor is from Windows, info is sized and hwnd belongs to this thread.
            unsafe {
                assert!(GetMonitorInfoW(HMONITOR(monitor.as_raw_hmonitor()), &mut info).as_bool());
                SetWindowPos(
                    hwnd,
                    None,
                    info.rcMonitor.left + 20,
                    info.rcMonitor.top + 20,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                )
                .expect("move window");
            }
            let screen = CaptureTarget::Monitor {
                device_name: monitor.device_name().expect("device"),
                monitor_path: None,
            };
            let expected = output_adapter(&screen).expect("display GPU");
            let map = display_map(&CaptureTarget::PrimaryMonitor, Some(window), true);
            assert_eq!(
                (map.output.as_ref(), &map.failure),
                (Some(&expected), &None)
            );
            assert_eq!(map.screens.iter().filter(|s| s.capturing).count(), 1);
            let index = map
                .screens
                .iter()
                .position(|s| s.capturing)
                .expect("active screen");
            assert_eq!(map.screens[index].card, map.output);
            println!("Display {}: {}", index + 1, expected.name);
            cards.push(expected.id);
        }
        // SAFETY: the test created this window on this thread.
        unsafe { DestroyWindow(hwnd) }.expect("destroy");
        assert!(cards.windows(2).any(|pair| pair[0] != pair[1]));
    }

    fn lookup(path: &str) -> Option<String> {
        (path == r"\\?\DISPLAY#GSM5B7F#UID4352").then(|| r"\\.\DISPLAY1".to_owned())
    }

    #[test]
    fn a_window_is_chosen_by_its_saved_title_then_by_having_one() {
        let titles = ["", "Game - menu", "Game - match"];
        assert_eq!(chosen_window(&titles, Some("match")), Some(2));
        assert_eq!(chosen_window(&titles, Some("lobby")), Some(1));
        assert_eq!(chosen_window(&titles, Some("")), Some(1));
        assert_eq!(chosen_window(&titles, None), Some(1));
        assert_eq!(chosen_window(&["", ""], Some("menu")), Some(0));
        assert_eq!(chosen_window(&[], Some("menu")), None);
    }

    #[test]
    fn a_known_monitor_is_found_under_its_new_gdi_name() {
        assert_eq!(
            current_device_name(
                r"\\.\DISPLAY2",
                Some(r"\\?\DISPLAY#GSM5B7F#UID4352"),
                lookup
            ),
            Some(r"\\.\DISPLAY1".to_owned())
        );
    }

    #[test]
    fn an_unplugged_monitor_is_not_replaced_by_another_one() {
        assert_eq!(
            current_device_name(r"\\.\DISPLAY2", Some(r"\\?\DISPLAY#OTHER"), lookup),
            None
        );
    }

    #[test]
    fn a_setting_saved_before_the_monitor_path_keeps_its_gdi_name() {
        assert_eq!(
            current_device_name(r"\\.\DISPLAY2", None, lookup),
            Some(r"\\.\DISPLAY2".to_owned())
        );
    }
}

use std::ops::Range;

use palaclips_engine::capture::{TargetInfo, chosen_window};
use palaclips_engine::config::{CaptureTarget, EngineConfig};
use palaclips_engine::events::SourceMode;

use crate::i18n::{Language, phrase, text};
use crate::status::AppStatus;
use crate::view::games::{app_name, known_name, same_exe};
use crate::view::status::{fell_back, source_mode};

pub mod previews;

pub const LIVE_WINDOWS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Monitor,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardState {
    Live,
    Minimized,
    Closed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub key: String,
    pub target: CaptureTarget,
    pub kind: CardKind,
    pub name: String,
    pub detail: String,
    pub process_id: Option<u32>,
    pub exe: Option<String>,
    pub state: CardState,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Board {
    pub monitors: Vec<Card>,
    pub windows: Vec<Card>,
    pub selected: Option<String>,
    pub capturing: Option<String>,
}

fn monitor_key(path: Option<&str>, device: &str) -> String {
    format!("monitor:{}", path.unwrap_or(device))
}

fn card(language: Language, target: &TargetInfo, config: &EngineConfig) -> Card {
    match target {
        TargetInfo::Monitor {
            device_name,
            monitor_path,
            name,
            width,
            height,
            refresh_rate,
            primary,
        } => {
            let mode = SourceMode {
                width: *width,
                height: *height,
                refresh_hz: Some(*refresh_rate),
            };
            let mut detail = source_mode(language, mode);
            if *primary {
                detail = format!("{detail} · {}", text(language, "settings.capture.primary"));
            }
            Card {
                key: monitor_key(monitor_path.as_deref(), device_name),
                target: CaptureTarget::Monitor {
                    device_name: device_name.clone(),
                    monitor_path: monitor_path.clone(),
                },
                kind: CardKind::Monitor,
                name: name.clone(),
                detail,
                process_id: None,
                exe: None,
                state: CardState::Live,
            }
        }
        TargetInfo::Window {
            exe_name,
            app_name,
            title,
            process_id,
            minimized,
            ..
        } => Card {
            key: format!("window:{process_id}:{title}"),
            target: CaptureTarget::Window {
                exe_name: exe_name.clone(),
                title_hint: Some(title.clone()),
            },
            kind: CardKind::Window,
            name: known_name(&config.storage.game_names, exe_name)
                .unwrap_or(app_name)
                .to_owned(),
            detail: title.clone(),
            process_id: Some(*process_id),
            exe: Some(exe_name.clone()),
            state: if *minimized {
                CardState::Minimized
            } else {
                CardState::Live
            },
        },
    }
}

fn selected_key(
    cards: &[Card],
    capture: &CaptureTarget,
    primary: Option<&String>,
) -> Option<String> {
    let found = match capture {
        CaptureTarget::PrimaryMonitor => return primary.cloned(),
        CaptureTarget::Monitor {
            device_name,
            monitor_path,
        } => cards
            .iter()
            .find(|card| match (&card.target, monitor_path) {
                (CaptureTarget::Monitor { monitor_path, .. }, Some(wanted)) => monitor_path
                    .as_ref()
                    .is_some_and(|path| path.eq_ignore_ascii_case(wanted)),
                (
                    CaptureTarget::Monitor {
                        device_name: device,
                        ..
                    },
                    None,
                ) => device.eq_ignore_ascii_case(device_name),
                _ => false,
            }),
        CaptureTarget::Window {
            exe_name,
            title_hint,
        } => {
            let of_the_app = |card: &&Card| {
                let exe = card.exe.as_ref();
                exe.is_some_and(|exe| same_exe(exe, exe_name))
            };
            let windows: Vec<&Card> = cards.iter().filter(of_the_app).collect();
            let titles: Vec<&str> = windows.iter().map(|card| card.detail.as_str()).collect();
            chosen_window(&titles, title_hint.as_deref()).map(|index| windows[index])
        }
    };
    found.map(|card| card.key.clone())
}

// What was chosen but is not there: a window that is closed, or a screen that is unplugged.
fn absent_card(language: Language, config: &EngineConfig) -> Option<Card> {
    let (kind, name, detail) = match &config.capture {
        CaptureTarget::PrimaryMonitor => return None,
        CaptureTarget::Monitor { device_name, .. } => {
            let name = text(language, "settings.capture.chosenScreen");
            (CardKind::Monitor, name, device_name)
        }
        CaptureTarget::Window { exe_name, .. } => {
            let name = app_name(&config.storage.game_names, exe_name);
            (CardKind::Window, name.to_owned(), exe_name)
        }
    };
    Some(Card {
        key: format!("closed:{detail}"),
        target: config.capture.clone(),
        kind,
        name,
        detail: detail.clone(),
        process_id: None,
        exe: None,
        state: CardState::Closed,
    })
}

// A window that cannot be captured leaves its place to its screen: no card is the captured one then.
pub fn captured_target(
    armed: bool,
    status: &AppStatus,
    captured: &EngineConfig,
) -> Option<CaptureTarget> {
    (armed && !fell_back(status)).then(|| captured.capture.clone())
}

// The badge follows what is captured, neither the draft nor the settings that wait for the end of a recording.
pub fn board(
    targets: &[TargetInfo],
    draft: &EngineConfig,
    captured: Option<&CaptureTarget>,
    language: Language,
) -> Board {
    let primary = targets.iter().find_map(|target| match target {
        TargetInfo::Monitor {
            primary: true,
            device_name,
            monitor_path,
            ..
        } => Some(monitor_key(monitor_path.as_deref(), device_name)),
        _ => None,
    });
    let mut cards: Vec<Card> = Vec::new();
    for target in targets {
        let card = card(language, target, draft);
        // Two windows of a process with the same title are one target: nothing tells them apart.
        if cards.iter().all(|known| known.key != card.key) {
            cards.push(card);
        }
    }
    let key_of = |capture: &CaptureTarget| selected_key(&cards, capture, primary.as_ref());
    let capturing = captured.and_then(key_of);
    let mut selected = key_of(&draft.capture);
    let (mut monitors, mut windows): (Vec<Card>, Vec<Card>) = cards
        .into_iter()
        .partition(|card| card.kind == CardKind::Monitor);
    if selected.is_none()
        && let Some(absent) = absent_card(language, draft)
    {
        selected = Some(absent.key.clone());
        let group = match absent.kind {
            CardKind::Monitor => &mut monitors,
            CardKind::Window => &mut windows,
        };
        group.insert(0, absent);
    }
    Board {
        monitors,
        windows,
        selected,
        capturing,
    }
}

impl Board {
    pub fn cards(&self) -> impl Iterator<Item = &Card> {
        self.monitors.iter().chain(&self.windows)
    }

    pub fn card(&self, key: &str) -> Option<&Card> {
        self.cards().find(|card| card.key == key)
    }

    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.cards().position(|card| card.key == key)
    }

    pub fn live(&self, previous: &[String]) -> Vec<String> {
        let can = |key: &String| {
            self.windows
                .iter()
                .any(|card| &card.key == key && card.state == CardState::Live)
        };
        let mut windows: Vec<String> = previous.iter().filter(|key| can(key)).cloned().collect();
        for card in &self.windows {
            if windows.len() >= LIVE_WINDOWS {
                break;
            }
            if card.state == CardState::Live && !windows.contains(&card.key) {
                windows.push(card.key.clone());
            }
        }
        windows.truncate(LIVE_WINDOWS);
        let there = |card: &&Card| card.state == CardState::Live;
        let monitors = self.monitors.iter().filter(there);
        monitors
            .map(|card| card.key.clone())
            .chain(windows)
            .collect()
    }

    pub fn focus_key(&self, focused: Option<&str>) -> Option<String> {
        let closed = self.cards().find(|card| card.state == CardState::Closed);
        focused
            .filter(|key| self.card(key).is_some())
            .map(str::to_owned)
            .or_else(|| closed.map(|card| card.key.clone()))
            .or_else(|| self.selected.clone())
            .or_else(|| self.cards().next().map(|card| card.key.clone()))
    }

    pub fn rows(&self, columns: usize) -> Vec<Range<usize>> {
        let columns = columns.max(1);
        let mut rows = Vec::new();
        let mut start = 0;
        for group in [self.monitors.len(), self.windows.len()] {
            let end = start + group;
            while start < end {
                let next = end.min(start + columns);
                rows.push(start..next);
                start = next;
            }
        }
        rows
    }
}

pub fn with_preview(live: &[String], key: &str) -> Vec<String> {
    let windows: Vec<&String> = live
        .iter()
        .filter(|entry| entry.starts_with("window:"))
        .collect();
    let dropped = (windows.len() >= LIVE_WINDOWS).then(|| windows[0].clone());
    live.iter()
        .filter(|entry| Some(*entry) != dropped.as_ref() && entry.as_str() != key)
        .cloned()
        .chain([key.to_owned()])
        .collect()
}

pub fn card_label(language: Language, card: &Card) -> String {
    let detail = match (card.state, card.kind) {
        (CardState::Closed, CardKind::Window) => {
            text(language, "settings.capture.notLaunchedLower")
        }
        (CardState::Closed, CardKind::Monitor) => text(language, "settings.capture.unpluggedLower"),
        _ => card.detail.clone(),
    };
    phrase(
        language,
        "settings.capture.card",
        &[
            ("name", card.name.clone().into()),
            ("detail", detail.into()),
        ],
    )
}

pub fn card_description(language: Language, capturing: bool) -> String {
    let key = capturing.then_some("settings.capture.capturing");
    key.map(|key| text(language, key)).unwrap_or_default()
}

pub fn placeholder_key(card: &Card, failed: bool) -> Option<&'static str> {
    match card.state {
        CardState::Closed if card.kind == CardKind::Monitor => Some("settings.capture.unplugged"),
        CardState::Closed => Some("settings.capture.notLaunched"),
        CardState::Minimized => Some("settings.capture.minimized"),
        CardState::Live => failed.then_some("settings.capture.previewUnavailable"),
    }
}

pub fn preview_label(language: Language, card: &Card) -> String {
    phrase(
        language,
        "settings.capture.previewOf",
        &[("name", card.name.clone().into())],
    )
}

pub fn with_target(config: &EngineConfig, card: &Card) -> EngineConfig {
    EngineConfig {
        capture: card.target.clone(),
        ..config.clone()
    }
}

pub fn offers_preview(card: &Card, live: &[String]) -> bool {
    card.kind == CardKind::Window && card.state == CardState::Live && !live.contains(&card.key)
}

#[cfg(test)]
mod tests;

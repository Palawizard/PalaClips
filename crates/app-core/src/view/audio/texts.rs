use palaclips_engine::config::{AudioSettings, CaptureTarget, EngineConfig};
use palaclips_engine::events::TrackKind;
use palaclips_engine::games::exe_stem;
use serde_json::json;

use super::Row;
use super::candidates::Candidate;
use crate::i18n::{Language, phrase, text};
use crate::view::format::bytes;
use crate::view::games::known_name;

const CALM_APP_TRACKS: usize = 12;
const TRACK_CPU_PERCENT_OF_CORE: usize = 5;
const TRACK_MEMORY_BYTES: u64 = 1_468_006;
const TRACK_BYTES_PER_MINUTE: u64 = 192_000 / 8 * 60;

fn named(language: Language, key: &str, name: &str) -> String {
    phrase(
        language,
        &format!("settings.audio.{key}"),
        &[("name", json!(name))],
    )
}

pub fn name_taken_text(language: Language, name: &str) -> String {
    named(language, "nameTaken", name)
}

pub fn add_label(language: Language, candidate: &Candidate) -> String {
    named(language, "addNamed", &candidate.name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixTexts {
    pub desktop_label: String,
    pub desktop_source: String,
    pub holds_the_microphone: String,
    pub microphone_label: String,
}

pub fn mix_texts(language: Language, audio: &AudioSettings) -> MixTexts {
    let said = |key| named(language, key, audio.full_mix_title());
    MixTexts {
        desktop_label: said("desktopLabel"),
        desktop_source: said("desktopSource"),
        holds_the_microphone: said("inFullMix"),
        microphone_label: said("inFullMixLabel"),
    }
}

// The names of the controls of a track, for a screen reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlLabels {
    pub name: String,
    pub offset: String,
    pub action: String,
}

pub fn control_labels(language: Language, row: &Row) -> ControlLabels {
    let action = if row.kind == TrackKind::Application {
        "remove"
    } else {
        "record"
    };
    let said = |key| named(language, key, &row.label);
    ControlLabels {
        name: said("trackName"),
        offset: said("offsetOf"),
        action: said(action),
    }
}

pub fn many_tracks_text(language: Language, audio: &AudioSettings) -> Option<String> {
    let extra = audio.app_tracks.len().checked_sub(CALM_APP_TRACKS + 1)? + 1;
    let size = |each: u64| json!(bytes(language, extra as u64 * each, 1));
    Some(phrase(
        language,
        "settings.audio.manyTracks",
        &[
            ("count", json!(extra)),
            ("calm", json!(CALM_APP_TRACKS)),
            ("cpu", json!(extra * TRACK_CPU_PERCENT_OF_CORE)),
            ("memory", size(TRACK_MEMORY_BYTES)),
            ("size", size(TRACK_BYTES_PER_MINUTE)),
        ],
    ))
}

// `source` is the application the game track records now, when the engine knows it.
pub fn track_detail(
    language: Language,
    config: &EngineConfig,
    row: &Row,
    source: Option<&str>,
    is_open: impl FnOnce(&str) -> bool,
) -> String {
    match (row.kind, &row.exe) {
        (TrackKind::Application, Some(exe)) => app_detail(language, exe, is_open(exe)),
        (TrackKind::Game, _) => game_detail(language, config, source),
        _ => String::new(),
    }
}

fn game_detail(language: Language, config: &EngineConfig, source: Option<&str>) -> String {
    match source {
        Some(exe) => {
            let known = known_name(&config.storage.game_names, exe);
            let name = known.unwrap_or_else(|| exe_stem(exe));
            phrase(language, "settings.audio.follows", &[("name", json!(name))])
        }
        None if matches!(config.capture, CaptureTarget::Window { .. }) => {
            text(language, "settings.audio.followsWindow")
        }
        None => text(language, "settings.audio.followsForeground"),
    }
}

fn app_detail(language: Language, exe: &str, launched: bool) -> String {
    if launched {
        return exe.to_owned();
    }
    phrase(
        language,
        "settings.audio.notLaunched",
        &[("exe", json!(exe))],
    )
}

// What a screen reader says of a track, before its controls.
pub fn track_label(
    language: Language,
    number: &str,
    name: &str,
    detail: &str,
    waits: bool,
) -> String {
    let mut label = format!("{number} {name}").trim_start().to_owned();
    let pending = text(language, "settings.audio.pendingApply");
    let waiting = if waits { pending.as_str() } else { "" };
    for part in [detail, waiting] {
        if !part.is_empty() {
            label = format!("{label}, {part}");
        }
    }
    label
}

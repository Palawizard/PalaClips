use palaclips_engine::config::{AudioSettings, CaptureTarget, EngineConfig};
use palaclips_engine::events::{Localized, TrackKind};
use palaclips_engine::games::exe_stem;
use palaclips_engine::replay::estimate_file_bytes;
use serde_json::json;

use super::Row;
use super::candidates::Candidate;
use crate::i18n::{Language, phrase, text};
use crate::view::format::{bytes, read_together, signed};
use crate::view::games::known_name;

const CALM_APP_TRACKS: usize = 12;
const TRACK_CPU_PERCENT_OF_CORE: usize = 5;
const TRACK_MEMORY_BYTES: u64 = 1_468_006;

fn named(language: Language, key: &str, name: &str) -> String {
    phrase(
        language,
        &format!("settings.audio.{key}"),
        &[("name", json!(name))],
    )
}

pub fn name_taken(name: &str) -> Localized {
    Localized::new("track_name_taken").with("name", name)
}

pub fn candidate_action(language: Language, candidate: &Candidate, for_game: bool) -> String {
    let key = if for_game { "chooseNamed" } else { "addNamed" };
    named(language, key, &candidate.name)
}

pub fn choose_game_label(language: Language, audio: &AudioSettings) -> String {
    named(language, "chooseAppFor", audio.game_title())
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlLabels {
    pub name: String,
    pub offset: String,
    pub tune: String,
    pub action: String,
}

pub fn has_gain(row: &Row) -> bool {
    row.kind == TrackKind::Microphone
}

pub fn control_labels(language: Language, row: &Row) -> ControlLabels {
    let action = if row.kind == TrackKind::Application {
        "remove"
    } else {
        "record"
    };
    let tune = if has_gain(row) {
        "tuneSound"
    } else {
        "tuneOffset"
    };
    let said = |key| named(language, key, &row.label);
    ControlLabels {
        name: said("trackName"),
        offset: said("offsetOf"),
        tune: said(tune),
        action: said(action),
    }
}

// What was changed behind the button of the track: once it is open, its fields say it.
pub fn tuning(language: Language, row: &Row, unfolded: bool) -> Vec<String> {
    if unfolded {
        return Vec::new();
    }
    let set = |value: i32, unit: &str, key: &str| {
        let value = phrase(language, unit, &[("value", json!(signed(value)))]);
        phrase(language, key, &[("value", json!(value))])
    };
    let offset = (row.offset != 0).then(|| set(row.offset, "units.ms", "settings.audio.offsetSet"));
    let gain = (row.gain != 0).then(|| set(row.gain, "units.db", "settings.audio.gainSet"));
    offset.into_iter().chain(gain).collect()
}

pub fn many_tracks_text(language: Language, audio: &AudioSettings) -> Option<String> {
    let extra = audio.app_tracks.len().checked_sub(CALM_APP_TRACKS + 1)? + 1;
    let size = |total: u64| json!(bytes(language, total, 1));
    Some(phrase(
        language,
        "settings.audio.manyTracks",
        &[
            ("count", json!(extra)),
            ("calm", json!(CALM_APP_TRACKS)),
            ("cpu", json!(extra * TRACK_CPU_PERCENT_OF_CORE)),
            ("memory", size(extra as u64 * TRACK_MEMORY_BYTES)),
            (
                "size",
                size(estimate_file_bytes(audio.total_kbps(extra), 60.0)),
            ),
        ],
    ))
}

pub fn track_detail(
    language: Language,
    config: &EngineConfig,
    row: &Row,
    source: Option<&str>,
    is_open: impl FnOnce(&str) -> bool,
) -> String {
    match (row.kind, &row.exe) {
        (TrackKind::Application, Some(exe)) => app_detail(language, exe, is_open(exe)),
        (TrackKind::Game, _) => match &config.audio.game_exe {
            Some(exe) => fixed_game_detail(language, config, exe, is_open(exe)),
            None => game_detail(language, config, source),
        },
        _ => String::new(),
    }
}

fn fixed_game_detail(
    language: Language,
    config: &EngineConfig,
    exe: &str,
    launched: bool,
) -> String {
    let key = if launched {
        "fixed"
    } else {
        "fixedNotLaunched"
    };
    let known = known_name(&config.storage.game_names, exe);
    named(language, key, known.unwrap_or(exe))
}

fn game_detail(language: Language, config: &EngineConfig, source: Option<&str>) -> String {
    match source {
        Some(exe) => {
            let known = known_name(&config.storage.game_names, exe);
            let name = known.unwrap_or_else(|| exe_stem(exe));
            named(language, "follows", name)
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

pub fn candidate_label(language: Language, candidate: &Candidate) -> String {
    read_together(language, &[&candidate.name, &candidate.exe])
}

pub fn track_label(
    language: Language,
    number: &str,
    name: &str,
    details: &[&str],
    waits: bool,
) -> String {
    let title = format!("{number} {name}");
    let pending = text(language, "settings.audio.pendingApply");
    let waiting = if waits { pending.as_str() } else { "" };
    read_together(
        language,
        &[&[title.trim_start()], details, &[waiting]].concat(),
    )
}

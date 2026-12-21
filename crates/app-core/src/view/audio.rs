use std::ops::RangeInclusive;

use palaclips_engine::config::{AppTrack, AudioSettings, CaptureTarget, EngineConfig};
use palaclips_engine::events::TrackKind;
use palaclips_engine::games::exe_stem;
use palaclips_engine::sources::AudioDevice;
use serde_json::json;

use crate::i18n::{Language, phrase, text};
use crate::view::format::bytes;
use crate::view::tracks::chosen_name;

pub mod candidates;

pub const CALM_APP_TRACKS: usize = 12;
const TRACK_CPU_PERCENT_OF_CORE: usize = 5;
const TRACK_MEMORY_BYTES: u64 = 1_468_006;
const TRACK_BYTES_PER_MINUTE: u64 = 192_000 / 8 * 60;
pub const OFFSET_MS: RangeInclusive<i32> = -1000..=1000;
pub const GAIN_DB: RangeInclusive<i32> = -20..=20;
pub const EXCEPT_PALACLIPS: &str = "except-palaclips";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub kind: TrackKind,
    pub label: String,
    pub enabled: bool,
    pub offset: i32,
    pub exe: Option<String>,
}

pub fn app_key(exe: &str) -> String {
    format!("app:{}", exe.to_lowercase())
}

pub fn rows(audio: &AudioSettings) -> Vec<Row> {
    let fixed = |key: &str, kind, label: &str, enabled, offset| Row {
        key: key.to_owned(),
        kind,
        label: label.to_owned(),
        enabled,
        offset,
        exe: None,
    };
    let apps = audio.app_tracks.iter().map(|track| Row {
        key: app_key(&track.exe_name),
        kind: TrackKind::Application,
        label: track.label.clone(),
        enabled: track.enabled,
        offset: track.sync_offset_ms,
        exe: Some(track.exe_name.clone()),
    });
    let mut rows = vec![
        fixed(
            "mix",
            TrackKind::Mix,
            audio.full_mix_title(),
            audio.record_full_mix,
            audio.full_mix_sync_offset_ms,
        ),
        fixed(
            "microphone",
            TrackKind::Microphone,
            audio.microphone_title(),
            audio.record_microphone,
            audio.microphone_sync_offset_ms,
        ),
    ];
    rows.extend(apps);
    rows.push(fixed(
        "game",
        TrackKind::Game,
        audio.game_title(),
        audio.auto_game_track,
        audio.game_sync_offset_ms,
    ));
    rows
}

// The number of a track counts the recorded ones only, as in a clip.
pub fn numbers(rows: &[Row]) -> Vec<Option<usize>> {
    let mut next = 0;
    let mut number = |row: &Row| {
        row.enabled.then(|| {
            next += 1;
            next - 1
        })
    };
    rows.iter().map(&mut number).collect()
}

// The tracks the engine records now: only they have a level to show.
pub fn running(saved: &AudioSettings, armed: bool, calibrating: bool) -> Vec<String> {
    if !armed || calibrating {
        return Vec::new();
    }
    let recorded = rows(saved).into_iter().filter(|row| row.enabled);
    recorded.map(|row| row.key).collect()
}

pub fn meter_index(running: &[String], key: &str) -> Option<usize> {
    running.iter().position(|known| known == key)
}

pub fn waits_for_apply(row: &Row, running: &[String], armed: bool, calibrating: bool) -> bool {
    armed && !calibrating && row.enabled && meter_index(running, &row.key).is_none()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameChoice {
    Keep,
    Taken(String),
    Rename(String),
}

pub fn name_choice(rows: &[Row], key: &str, typed: &str) -> NameChoice {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let current = rows.iter().find(|row| row.key == key);
    if name.is_empty() || current.is_none_or(|row| row.label == name) {
        return NameChoice::Keep;
    }
    let taken = rows
        .iter()
        .any(|row| row.key != key && row.label.to_lowercase() == name.to_lowercase());
    if taken {
        NameChoice::Taken(name)
    } else {
        NameChoice::Rename(name)
    }
}

pub fn name_taken_text(language: Language, name: &str) -> String {
    phrase(
        language,
        "settings.audio.nameTaken",
        &[("name", json!(name))],
    )
}

fn with_app(audio: &AudioSettings, exe: &str, change: impl Fn(&mut AppTrack)) -> AudioSettings {
    let mut audio = audio.clone();
    let tracks = audio.app_tracks.iter_mut();
    tracks
        .filter(|track| track.exe_name == exe)
        .for_each(change);
    audio
}

pub fn renamed(audio: &AudioSettings, row: &Row, label: &str) -> AudioSettings {
    let names = &audio.default_names;
    let mut next = audio.clone();
    match (row.kind, &row.exe) {
        (TrackKind::Mix, _) => next.full_mix_label = chosen_name(label, &names.mix),
        (TrackKind::Microphone, _) => {
            next.microphone_label = chosen_name(label, &names.microphone);
        }
        (TrackKind::Game, _) => next.game_label = chosen_name(label, &names.game),
        (TrackKind::Application, Some(exe)) => {
            return with_app(audio, exe, |track| track.label = label.to_owned());
        }
        (TrackKind::Application, None) => {}
    }
    next
}

pub fn with_offset(audio: &AudioSettings, row: &Row, offset: i32) -> AudioSettings {
    let mut next = audio.clone();
    match (row.kind, &row.exe) {
        (TrackKind::Mix, _) => next.full_mix_sync_offset_ms = offset,
        (TrackKind::Microphone, _) => next.microphone_sync_offset_ms = offset,
        (TrackKind::Game, _) => next.game_sync_offset_ms = offset,
        (TrackKind::Application, Some(exe)) => {
            return with_app(audio, exe, |track| track.sync_offset_ms = offset);
        }
        (TrackKind::Application, None) => {}
    }
    next
}

// An application track has no switch: it is removed instead.
pub fn recorded(audio: &AudioSettings, kind: TrackKind, enabled: bool) -> AudioSettings {
    let mut next = audio.clone();
    match kind {
        TrackKind::Mix => next.record_full_mix = enabled,
        TrackKind::Microphone => next.record_microphone = enabled,
        TrackKind::Game => next.auto_game_track = enabled,
        TrackKind::Application => {}
    }
    next
}

pub fn is_tracked(audio: &AudioSettings, exe: &str) -> bool {
    let exe = exe.to_lowercase();
    let mut tracks = audio.app_tracks.iter();
    tracks.any(|track| track.exe_name.to_lowercase() == exe)
}

pub fn without_app(audio: &AudioSettings, exe: &str) -> AudioSettings {
    let mut next = audio.clone();
    next.app_tracks.retain(|track| track.exe_name != exe);
    next
}

pub fn with_new_app(audio: &AudioSettings, exe: &str, label: &str) -> AudioSettings {
    let mut next = audio.clone();
    next.app_tracks.push(AppTrack {
        exe_name: exe.to_owned(),
        label: label.to_owned(),
        enabled: true,
        sync_offset_ms: 0,
    });
    next
}

// What was typed in a number field: nothing readable keeps the value shown before.
pub fn typed_number(typed: &str, range: &RangeInclusive<i32>) -> Option<i32> {
    let number: f64 = typed.trim().replace(',', ".").parse().ok()?;
    number
        .is_finite()
        .then(|| (number.round() as i32).clamp(*range.start(), *range.end()))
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
pub fn game_detail(language: Language, config: &EngineConfig, source: Option<&str>) -> String {
    match source {
        Some(exe) => {
            let known = config.storage.game_names.get(&exe.to_lowercase());
            let name = known.map_or_else(|| exe_stem(exe), |name| name.as_str());
            phrase(language, "settings.audio.follows", &[("name", json!(name))])
        }
        None if matches!(config.capture, CaptureTarget::Window { .. }) => {
            text(language, "settings.audio.followsWindow")
        }
        None => text(language, "settings.audio.followsForeground"),
    }
}

pub fn app_detail(language: Language, exe: &str, launched: bool) -> String {
    if launched {
        return exe.to_owned();
    }
    phrase(
        language,
        "settings.audio.notLaunched",
        &[("exe", json!(exe))],
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceChoice {
    pub id: String,
    pub label: String,
}

// The first choice has no id: it follows the default device of Windows.
pub fn device_choices(language: Language, devices: &[AudioDevice]) -> Vec<DeviceChoice> {
    let fallback = devices.iter().find(|device| device.default);
    let label = match fallback {
        Some(device) => phrase(
            language,
            "settings.audio.defaultDeviceNamed",
            &[("name", json!(device.name))],
        ),
        None => text(language, "settings.audio.defaultDevice"),
    };
    let default = DeviceChoice {
        id: String::new(),
        label,
    };
    let listed = devices.iter().map(|device| DeviceChoice {
        id: device.id.clone(),
        label: device.name.clone(),
    });
    std::iter::once(default).chain(listed).collect()
}

pub fn desktop_choices(language: Language, outputs: &[AudioDevice]) -> Vec<DeviceChoice> {
    let all_but_own = DeviceChoice {
        id: EXCEPT_PALACLIPS.to_owned(),
        label: text(language, "settings.audio.exceptPalaClips"),
    };
    let devices = device_choices(language, outputs);
    std::iter::once(all_but_own).chain(devices).collect()
}

pub fn desktop_choice(audio: &AudioSettings) -> &str {
    if audio.desktop_excludes_palaclips {
        EXCEPT_PALACLIPS
    } else {
        audio.output_device_id.as_deref().unwrap_or_default()
    }
}

pub fn with_desktop_choice(audio: &AudioSettings, id: &str) -> AudioSettings {
    let mut next = audio.clone();
    next.desktop_excludes_palaclips = id == EXCEPT_PALACLIPS;
    if !next.desktop_excludes_palaclips {
        next.output_device_id = device_id(id);
    }
    next
}

pub fn device_id(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_owned())
}

// A device that was unplugged is still the chosen one: the first choice would say it changed.
pub fn chosen(language: Language, choices: &mut Vec<DeviceChoice>, id: &str) -> usize {
    if let Some(index) = choices.iter().position(|choice| choice.id == id) {
        return index;
    }
    choices.push(DeviceChoice {
        id: id.to_owned(),
        label: text(language, "settings.audio.missingDevice"),
    });
    choices.len() - 1
}

#[cfg(test)]
mod tests;

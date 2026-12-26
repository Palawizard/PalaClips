use palaclips_engine::config::{AppTrack, AudioSettings};
use palaclips_engine::events::TrackKind;
use palaclips_engine::sources::AudioDevice;
use serde_json::json;

use crate::i18n::{Language, phrase, text};
use crate::view::choices::Offer;
use crate::view::format::typed_name;
use crate::view::games::same_exe;
use crate::view::last_list::LastList;
use crate::view::tracks::chosen_name;

pub mod candidates;
pub mod state;
pub mod texts;

pub const EXCEPT_PALACLIPS: &str = "except-palaclips";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub kind: TrackKind,
    pub label: String,
    pub enabled: bool,
    pub offset: i32,
    // In whole decibels, as its field has it: only the microphone has a gain.
    pub gain: i32,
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
        gain: 0,
        exe: None,
    };
    let apps = audio.app_tracks.iter().map(|track| Row {
        key: app_key(&track.exe_name),
        kind: TrackKind::Application,
        label: track.label.clone(),
        enabled: track.enabled,
        offset: track.sync_offset_ms,
        gain: 0,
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
        Row {
            gain: audio.microphone_gain_db.round() as i32,
            ..fixed(
                "microphone",
                TrackKind::Microphone,
                audio.microphone_title(),
                audio.record_microphone,
                audio.microphone_sync_offset_ms,
            )
        },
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

// With the captured settings, the tracks that have a level to show.
pub fn running_tracks(audio: &AudioSettings, armed: bool) -> Vec<String> {
    if !armed {
        return Vec::new();
    }
    let recorded = rows(audio).into_iter().filter(|row| row.enabled);
    recorded.map(|row| row.key).collect()
}

pub fn meter_index(running: &[String], key: &str) -> Option<usize> {
    running.iter().position(|known| known == key)
}

pub fn waits_for_apply(row: &Row, applied: &[String], armed: bool) -> bool {
    armed && row.enabled && !applied.contains(&row.key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameChoice {
    Keep,
    Taken(String),
    Rename(String),
}

pub fn name_choice(rows: &[Row], key: &str, typed: &str) -> NameChoice {
    let name = typed_name(typed);
    let current = rows.iter().find(|row| row.key == key);
    if name.is_empty() || current.is_none_or(|row| row.label == name) {
        return NameChoice::Keep;
    }
    if is_taken(rows.iter().filter(|row| row.key != key), &name) {
        NameChoice::Taken(name)
    } else {
        NameChoice::Rename(name)
    }
}

fn is_taken<'a>(mut rows: impl Iterator<Item = &'a Row>, name: &str) -> bool {
    rows.any(|row| row.label.to_lowercase() == name.to_lowercase())
}

// Two tracks with one name could not be told apart in a clip.
fn free_name(audio: &AudioSettings, name: &str) -> String {
    let rows = rows(audio);
    let numbered = (2..).map(|number| format!("{name} ({number})"));
    let mut names = std::iter::once(name.to_owned()).chain(numbered);
    let free = names.find(|name| !is_taken(rows.iter(), name));
    free.unwrap_or_else(|| name.to_owned())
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
    let apps = audio.app_tracks.iter().map(|track| &track.exe_name);
    let game = audio.game_exe.iter().filter(|_| audio.auto_game_track);
    apps.chain(game).any(|known| same_exe(known, exe))
}

// Without an application, the track follows the game by itself.
pub fn with_game_app(audio: &AudioSettings, exe: Option<&str>) -> AudioSettings {
    AudioSettings {
        game_exe: exe.map(str::to_owned),
        ..audio.clone()
    }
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
        label: free_name(audio, label),
        enabled: true,
        sync_offset_ms: 0,
    });
    next
}

// The first choice has no id: it follows the default device of Windows.
pub fn device_choices(language: Language, devices: &[AudioDevice]) -> Vec<Offer<String>> {
    let fallback = devices.iter().find(|device| device.default);
    let label = match fallback {
        Some(device) => phrase(
            language,
            "settings.audio.defaultDeviceNamed",
            &[("name", json!(device.name))],
        ),
        None => text(language, "settings.audio.defaultDevice"),
    };
    let default = Offer::new(String::new(), label);
    let listed = devices.iter();
    let listed = listed.map(|device| Offer::new(device.id.clone(), device.name.clone()));
    std::iter::once(default).chain(listed).collect()
}

pub fn desktop_choices(language: Language, outputs: &[AudioDevice]) -> Vec<Offer<String>> {
    let all_but_own = Offer::new(
        EXCEPT_PALACLIPS.to_owned(),
        text(language, "settings.audio.exceptPalaClips"),
    );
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

pub fn microphone_choice(audio: &AudioSettings) -> &str {
    audio.microphone_device_id.as_deref().unwrap_or_default()
}

pub fn is_unplugged(audio: &AudioSettings, inputs: &LastList<AudioDevice>) -> bool {
    let chosen = microphone_choice(audio);
    let there = inputs.items().iter().any(|device| device.id == chosen);
    inputs.is_known() && !chosen.is_empty() && !there
}

// The track of the microphone would stay silent.
pub fn nothing_to_record(audio: &AudioSettings, inputs: &LastList<AudioDevice>) -> bool {
    is_unplugged(audio, inputs) || (inputs.is_known() && inputs.items().is_empty())
}

pub fn microphone_offers(
    language: Language,
    audio: &AudioSettings,
    inputs: &LastList<AudioDevice>,
) -> Vec<Offer<String>> {
    if !inputs.is_known() {
        return Vec::new();
    }
    let choices = device_choices(language, inputs.items());
    with_the_chosen(language, choices, microphone_choice(audio))
}

// The desktop then holds what PalaClips plays: its clips and its confirmation sound.
pub fn records_own_sounds(audio: &AudioSettings) -> bool {
    audio.desktop_in_full_mix && !audio.desktop_excludes_palaclips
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
pub fn with_the_chosen(
    language: Language,
    mut choices: Vec<Offer<String>>,
    id: &str,
) -> Vec<Offer<String>> {
    if choices.iter().all(|choice| choice.value != id) {
        let missing = text(language, "settings.audio.missingDevice");
        choices.push(Offer::new(id.to_owned(), missing));
    }
    choices
}

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use palaclips_app_core::i18n::{Language, phrase};
use palaclips_app_core::status::AppStatus;
use palaclips_app_core::view::audio::candidates::{Candidate, running_processes};
use palaclips_app_core::view::audio::{
    Row, app_detail, game_detail, meter_index, name_taken_text, numbers, rows, running,
    waits_for_apply,
};
use palaclips_app_core::view::tracks::{app_order, track_color};
use palaclips_engine::EngineConfig;
use palaclips_engine::events::TrackKind;

use super::state::State;
use crate::app_icons::AppIcons;
use crate::tiles::color_index;
use crate::ui::{AudioCandidate, AudioTrack, TrackIcon};

pub fn named(language: Language, key: &str, name: &str) -> String {
    phrase(language, key, &[("name", name.into())])
}

pub fn icon_of(kind: TrackKind) -> TrackIcon {
    match kind {
        TrackKind::Mix => TrackIcon::Mix,
        TrackKind::Microphone => TrackIcon::Microphone,
        TrackKind::Game => TrackIcon::Game,
        TrackKind::Application => TrackIcon::Application,
    }
}

pub struct Scene<'a> {
    pub language: Language,
    pub config: &'a EngineConfig,
    pub saved: &'a EngineConfig,
    pub armed: bool,
    pub calibrating: bool,
    pub engine: &'a AppStatus,
    pub state: &'a State,
    pub icons: &'a AppIcons,
}

impl Scene<'_> {
    pub fn running(&self) -> Vec<String> {
        running(&self.saved.audio, self.armed, self.calibrating)
    }

    pub fn tracks(&self) -> Vec<AudioTrack> {
        let rows = rows(&self.config.audio);
        let numbers = numbers(&rows);
        let running = self.running();
        let order = app_order(&self.config.audio);
        let launched = running_processes(&self.state.open(self.config));
        rows.iter()
            .zip(numbers)
            .map(|(row, number)| {
                let color = track_color(row.kind, &row.label, &order);
                let refused = self.state.refused_names.get(&row.key);
                AudioTrack {
                    key: row.key.as_str().into(),
                    name: row.label.as_str().into(),
                    number: number
                        .map(|number| format!("{:02}", number + 1))
                        .unwrap_or_default()
                        .into(),
                    icon: icon_of(row.kind),
                    picture: self.picture(row),
                    color: color_index(color),
                    recorded: row.enabled,
                    offset: row.offset,
                    meter: meter_index(&running, &row.key).map_or(-1, |index| index as i32),
                    waits: waits_for_apply(row, &running, self.armed, self.calibrating),
                    detail: self.detail(row, &running, &launched).into(),
                    name_error: refused
                        .map(|name| name_taken_text(self.language, name))
                        .unwrap_or_default()
                        .into(),
                    name_label: self.labelled("trackName", row),
                    offset_label: self.labelled("offsetOf", row),
                    action_label: self.labelled(
                        if row.kind == TrackKind::Application {
                            "remove"
                        } else {
                            "record"
                        },
                        row,
                    ),
                }
            })
            .collect()
    }

    fn labelled(&self, key: &str, row: &Row) -> slint::SharedString {
        named(self.language, &format!("settings.audio.{key}"), &row.label).into()
    }

    fn picture(&self, row: &Row) -> slint::Image {
        let exe = row.exe.as_deref();
        exe.map(|exe| self.icons.get(exe)).unwrap_or_default()
    }

    fn detail(&self, row: &Row, running: &[String], launched: &HashMap<String, u32>) -> String {
        match (row.kind, &row.exe) {
            (TrackKind::Application, Some(exe)) => app_detail(
                self.language,
                exe,
                launched.contains_key(&exe.to_lowercase()),
            ),
            (TrackKind::Game, _) => {
                let track =
                    meter_index(running, &row.key).and_then(|index| self.engine.tracks.get(index));
                let source = track.and_then(|track| track.source.as_deref());
                game_detail(self.language, self.config, source)
            }
            _ => String::new(),
        }
    }

    pub fn candidate(&self, candidate: &Candidate) -> AudioCandidate {
        AudioCandidate {
            exe: candidate.exe.as_str().into(),
            name: candidate.name.as_str().into(),
            picture: self.icons.get(&candidate.exe),
            has_level: candidate.peak.is_some(),
            add_label: named(self.language, "settings.audio.addNamed", &candidate.name).into(),
        }
    }
}

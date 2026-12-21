use std::collections::HashMap;

use palaclips_app_core::i18n::Language;
use palaclips_app_core::status::AppStatus;
use palaclips_app_core::view::audio::candidates::{Candidate, running_processes};
use palaclips_app_core::view::audio::state::AudioState;
use palaclips_app_core::view::audio::texts::{
    add_label, control_labels, name_taken_text, track_detail, track_label,
};
use palaclips_app_core::view::audio::{Row, meter_index, numbers, rows, running, waits_for_apply};
use palaclips_app_core::view::format::track_number;
use palaclips_app_core::view::tracks::{app_order, track_color};
use palaclips_engine::EngineConfig;
use palaclips_engine::events::TrackKind;

use crate::app_icons::AppIcons;
use crate::tiles::color_index;
use crate::ui::{AudioCandidate, AudioTrack, TrackIcon};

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
    pub state: &'a AudioState,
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
                let refused = refused.map(|name| name_taken_text(self.language, name));
                let number = number.map(track_number).unwrap_or_default();
                let detail = self.detail(row, &running, &launched);
                let waits = waits_for_apply(row, &running, self.armed, self.calibrating);
                let controls = control_labels(self.language, row);
                AudioTrack {
                    key: row.key.as_str().into(),
                    name: row.label.as_str().into(),
                    label: track_label(self.language, &number, &row.label, &detail, waits).into(),
                    number: number.into(),
                    icon: icon_of(row.kind),
                    picture: self.picture(row),
                    color: color_index(color),
                    recorded: row.enabled,
                    offset: row.offset,
                    meter: meter_index(&running, &row.key).map_or(-1, |index| index as i32),
                    waits,
                    detail: detail.into(),
                    name_error: refused.unwrap_or_default().into(),
                    name_label: controls.name.into(),
                    offset_label: controls.offset.into(),
                    action_label: controls.action.into(),
                }
            })
            .collect()
    }

    fn picture(&self, row: &Row) -> slint::Image {
        let exe = row.exe.as_deref();
        exe.map(|exe| self.icons.get(exe)).unwrap_or_default()
    }

    fn detail(&self, row: &Row, running: &[String], launched: &HashMap<String, u32>) -> String {
        let track = meter_index(running, &row.key).and_then(|index| self.engine.tracks.get(index));
        let source = track.and_then(|track| track.source.as_deref());
        track_detail(self.language, self.config, row, source, |exe| {
            !self.state.knows_the_apps() || launched.contains_key(&exe.to_lowercase())
        })
    }

    pub fn candidate(&self, candidate: &Candidate) -> AudioCandidate {
        AudioCandidate {
            exe: candidate.exe.as_str().into(),
            name: candidate.name.as_str().into(),
            picture: self.icons.get(&candidate.exe),
            has_level: candidate.peak.is_some(),
            add_label: add_label(self.language, candidate).into(),
        }
    }
}

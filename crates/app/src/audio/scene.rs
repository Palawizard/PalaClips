use std::collections::HashMap;

use palaclips_app_core::i18n::Language;
use palaclips_app_core::status::AppStatus;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::audio::candidates::{Candidate, running_processes};
use palaclips_app_core::view::audio::state::AudioState;
use palaclips_app_core::view::audio::texts::{
    candidate_action, candidate_label, control_labels, has_gain, name_taken, track_detail,
    track_label, tuning,
};
use palaclips_app_core::view::audio::{
    Row, meter_index, numbers, rows, running_tracks, waits_for_apply,
};
use palaclips_app_core::view::format::track_number;
use palaclips_app_core::view::tracks::{app_order, track_color};
use palaclips_engine::EngineConfig;

use crate::app_icons::AppIcons;
use crate::tiles::{color_index, icon_of};
use crate::ui::{AudioCandidate, AudioTrack};

pub struct Scene<'a> {
    pub language: Language,
    pub config: &'a EngineConfig,
    pub saved: &'a EngineConfig,
    pub captured: &'a EngineConfig,
    pub armed: bool,
    pub engine: &'a AppStatus,
    pub state: &'a AudioState,
    pub icons: &'a AppIcons,
}

impl Scene<'_> {
    pub fn running(&self) -> Vec<String> {
        running_tracks(&self.captured.audio, self.armed)
    }

    pub fn tracks(&self) -> Vec<AudioTrack> {
        let rows = rows(&self.config.audio);
        let numbers = numbers(&rows);
        let running = self.running();
        let applied = running_tracks(&self.saved.audio, self.armed);
        let order = app_order(&self.config.audio);
        let launched = running_processes(&self.state.open(self.config));
        rows.iter()
            .zip(numbers)
            .map(|(row, number)| {
                let color = track_color(row.kind, &row.label, &order);
                let refused = self.state.refused_names.get(&row.key);
                let refused = refused.map(|name| message(self.language, &name_taken(name)));
                let number = number.map(track_number).unwrap_or_default();
                let detail = self.detail(row, &running, &launched);
                let waits = waits_for_apply(row, &applied, self.armed);
                let controls = control_labels(self.language, row);
                let unfolded = self.state.is_unfolded(&row.key);
                let tuned = tuning(self.language, row, unfolded);
                let said = tuned.iter().map(String::as_str);
                let details: Vec<&str> = std::iter::once(&*detail).chain(said).collect();
                AudioTrack {
                    key: row.key.as_str().into(),
                    name: row.label.as_str().into(),
                    label: track_label(self.language, &number, &row.label, &details, waits).into(),
                    number: number.into(),
                    icon: icon_of(row.kind),
                    picture: self.picture(row),
                    color: color_index(color),
                    recorded: row.enabled,
                    offset: row.offset,
                    has_gain: has_gain(row),
                    meter: meter_index(&running, &row.key).map_or(-1, |index| index as i32),
                    waits,
                    detail: detail.into(),
                    tuned: tuned.join(" · ").into(),
                    unfolded,
                    name_error: refused.unwrap_or_default().into(),
                    name_label: controls.name.into(),
                    offset_label: controls.offset.into(),
                    tune_label: controls.tune.into(),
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
        // Until it is applied, the engine still follows what was chosen before.
        let same_choice = self.captured.audio.game_exe == self.config.audio.game_exe;
        let source = track.and_then(|track| track.source.as_deref());
        let source = source.filter(|_| same_choice);
        track_detail(self.language, self.config, row, source, |exe| {
            !self.state.apps.are_known() || launched.contains_key(&exe.to_lowercase())
        })
    }

    pub fn candidate(&self, candidate: &Candidate) -> AudioCandidate {
        AudioCandidate {
            exe: candidate.exe.as_str().into(),
            name: candidate.name.as_str().into(),
            label: candidate_label(self.language, candidate).into(),
            picture: self.icons.get(&candidate.exe),
            has_level: candidate.peak.is_some(),
            action_label: candidate_action(self.language, candidate, self.state.choosing_game)
                .into(),
        }
    }
}

use palaclips_engine::calibrate::Calibration;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::{Localized, TrackKind};
use serde_json::json;

use crate::i18n::{Language, phrase, text};
use crate::view::format::{UNKNOWN, read_together, signed};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Confirm,
    Running,
    Done,
}

#[derive(Debug, Default)]
pub struct Assistant {
    phase: Phase,
    result: Option<Calibration>,
    calibrated: bool,
    error: Option<Localized>,
}

impl Assistant {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn is_running(&self) -> bool {
        self.phase == Phase::Running
    }

    pub fn result(&self) -> Option<&Calibration> {
        self.result.as_ref()
    }

    pub fn error(&self) -> Option<&Localized> {
        self.error.as_ref()
    }

    pub fn button_key(&self) -> &'static str {
        if self.calibrated {
            "settings.calibration.recalibrate"
        } else {
            "settings.calibration.calibrate"
        }
    }

    // What waits for "Apply" would be saved by the stop of the replay, in the middle of the measure.
    pub fn can_ask(&self, change_waits: bool) -> bool {
        !change_waits && matches!(self.phase, Phase::Idle | Phase::Done)
    }

    pub fn can_start(&self, change_waits: bool) -> bool {
        !change_waits && self.phase == Phase::Confirm
    }

    // Nor is that change applied together with the proposals.
    pub fn can_apply(&self, change_waits: bool, rows: &[ResultRow]) -> bool {
        let proposes = rows.iter().any(|row| row.proposed.is_some());
        !change_waits && self.phase == Phase::Done && proposes
    }

    // What another window has left: a measure that still runs, a result nobody applied nor ignored.
    pub fn resume(&mut self, runs: bool, last: Option<Calibration>) {
        if let (None, Some(last)) = (&self.result, last) {
            self.finished(Ok(last));
        }
        if runs {
            self.start();
        }
    }

    pub fn ask(&mut self) {
        if !self.is_running() {
            self.error = None;
            self.phase = Phase::Confirm;
        }
    }

    pub fn give_up(&mut self) {
        self.phase = self.at_rest();
    }

    // The last result is still to be applied or ignored.
    fn at_rest(&self) -> Phase {
        if self.result.is_some() {
            Phase::Done
        } else {
            Phase::Idle
        }
    }

    // False when it runs already.
    pub fn start(&mut self) -> bool {
        self.error = None;
        std::mem::replace(&mut self.phase, Phase::Running) != Phase::Running
    }

    pub fn finished(&mut self, answer: Result<Calibration, Localized>) {
        match answer {
            Ok(calibration) => {
                self.result = Some(calibration);
                self.calibrated = true;
                self.error = None;
                self.phase = Phase::Done;
            }
            Err(error) => {
                self.error = Some(error);
                self.phase = self.at_rest();
            }
        }
    }

    // Applied or ignored: this result is over.
    pub fn close(&mut self) {
        self.result = None;
        self.phase = Phase::Idle;
    }
}

// The delay of a chain of virtual devices is not the same after a restart.
pub fn is_a_virtual_chain(exe: &str) -> bool {
    let name = exe.to_lowercase().replace(' ', "");
    ["voicemeeter", "lighthost"]
        .iter()
        .any(|chain| name.starts_with(chain))
}

pub fn warning_text(language: Language, armed: bool) -> String {
    let warning = text(language, "settings.calibration.warning");
    if !armed {
        return warning;
    }
    let restarts = text(language, "settings.calibration.warningArmed");
    format!("{warning} {restarts}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultRow {
    pub title: String,
    pub measured: String,
    pub proposed: Option<i32>,
}

pub fn result_rows(
    language: Language,
    calibration: &Calibration,
    audio: &AudioSettings,
) -> Vec<ResultRow> {
    let said = |key: &str| text(language, &format!("settings.calibration.{key}"));
    let measured = |kind| measured_text(language, calibration, kind);
    let row = |title: &str, measured, proposed| ResultRow {
        title: title.to_owned(),
        measured,
        proposed,
    };
    let mut rows = Vec::new();
    if audio.record_full_mix {
        let unmeasured = if audio.desktop_excludes_palaclips {
            "sameCapture"
        } else {
            "notMeasured"
        };
        rows.push(row(
            audio.full_mix_title(),
            measured(TrackKind::Mix).unwrap_or_else(|| said(unmeasured)),
            calibration.mix_ms,
        ));
    }
    if audio.record_microphone {
        rows.push(row(
            audio.microphone_title(),
            measured(TrackKind::Microphone).unwrap_or_else(|| said("micNotMeasured")),
            calibration.microphone_ms,
        ));
    }
    for track in &audio.app_tracks {
        let proposed = proposed_for(calibration, &track.exe_name);
        rows.push(row(&track.label, said("sameCapture"), proposed));
    }
    let reference = measured(TrackKind::Game).map_or_else(
        || said("referenceMissing"),
        |measure| {
            phrase(
                language,
                "settings.calibration.reference",
                &[("measure", json!(measure))],
            )
        },
    );
    rows.push(row(audio.game_title(), reference, calibration.game_ms));
    rows
}

fn measured_text(language: Language, calibration: &Calibration, kind: TrackKind) -> Option<String> {
    let track = calibration.tracks.iter().find(|track| track.kind == kind)?;
    let late = track.measurement?.late_ms.round() as i64;
    let key = if late < 0 {
        "settings.calibration.early"
    } else {
        "settings.calibration.late"
    };
    Some(phrase(language, key, &[("ms", json!(late.abs()))]))
}

fn proposed_for(calibration: &Calibration, exe: &str) -> Option<i32> {
    let mut proposals = calibration.apps.iter();
    let found = proposals.find(|proposal| proposal.exe_name == exe);
    found.map(|proposal| proposal.offset_ms)
}

pub fn proposed_text(language: Language, proposed: Option<i32>) -> String {
    let Some(ms) = proposed else {
        return UNKNOWN.into();
    };
    phrase(language, "units.ms", &[("value", json!(signed(ms)))])
}

pub fn result_label(language: Language, row: &ResultRow) -> String {
    let proposed = text(language, "settings.calibration.proposed");
    let proposed = format!("{proposed} {}", proposed_text(language, row.proposed));
    read_together(language, &[&row.title, &row.measured, &proposed])
}

// What was not measured keeps its offset.
pub fn with_proposals(audio: &AudioSettings, calibration: &Calibration) -> AudioSettings {
    let mut next = audio.clone();
    for (offset, proposed) in [
        (&mut next.full_mix_sync_offset_ms, calibration.mix_ms),
        (
            &mut next.microphone_sync_offset_ms,
            calibration.microphone_ms,
        ),
        (&mut next.game_sync_offset_ms, calibration.game_ms),
    ] {
        *offset = proposed.unwrap_or(*offset);
    }
    for track in &mut next.app_tracks {
        let proposed = proposed_for(calibration, &track.exe_name);
        track.sync_offset_ms = proposed.unwrap_or(track.sync_offset_ms);
    }
    next
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_chain_of_virtual_devices_is_known_by_its_programs() {
        for exe in [
            "voicemeeter8x64.exe",
            "VoicemeeterPro.exe",
            "Light Host.exe",
            "LightHost.exe",
        ] {
            assert!(is_a_virtual_chain(exe), "{exe}");
        }
        for exe in ["Discord.exe", "lightroom.exe", "voice.exe"] {
            assert!(!is_a_virtual_chain(exe), "{exe}");
        }
    }

    use palaclips_engine::calibrate::{AppProposal, Measurement, TrackMeasurement};
    use palaclips_engine::config::AppTrack;

    use super::*;

    fn measured(kind: TrackKind, late_ms: Option<f64>) -> TrackMeasurement {
        TrackMeasurement {
            kind,
            title: String::new(),
            measurement: late_ms.map(|late_ms| Measurement {
                pairs: 10,
                late_ms,
                spread_ms: 1.0,
            }),
        }
    }

    fn calibration() -> Calibration {
        Calibration {
            tracks: vec![
                measured(TrackKind::Mix, None),
                measured(TrackKind::Microphone, Some(411.6)),
                measured(TrackKind::Game, Some(-12.4)),
            ],
            mix_ms: None,
            microphone_ms: Some(-424),
            game_ms: Some(0),
            apps: vec![AppProposal {
                exe_name: "Discord.exe".into(),
                offset_ms: 12,
            }],
        }
    }

    fn audio() -> AudioSettings {
        let track = |name: &str, offset| AppTrack {
            exe_name: format!("{name}.exe"),
            label: name.into(),
            enabled: true,
            sync_offset_ms: offset,
        };
        AudioSettings {
            full_mix_sync_offset_ms: 7,
            game_sync_offset_ms: 30,
            app_tracks: vec![track("Discord", 0), track("Spotify", 40)],
            ..AudioSettings::default()
        }
    }

    #[test]
    fn the_restart_of_the_replay_is_only_told_while_it_records() {
        let alone = warning_text(Language::Fr, false);
        let armed = warning_text(Language::Fr, true);
        assert!(armed.starts_with(&alone) && armed.len() > alone.len());
    }

    #[test]
    fn each_track_says_what_was_measured_and_what_is_proposed() {
        let rows = result_rows(Language::Fr, &calibration(), &audio());
        let said: Vec<_> = rows
            .iter()
            .map(|row| {
                let proposed = proposed_text(Language::Fr, row.proposed);
                (row.title.as_str(), row.measured.as_str(), proposed)
            })
            .collect();
        let same = "même capture que la référence";
        let expected = [
            ("Mix complet", same, "—"),
            ("Micro", "son en retard de 412 ms", "−424 ms"),
            ("Discord", same, "+12 ms"),
            ("Spotify", same, "—"),
            ("Jeu", "référence, son en avance de 12 ms", "0 ms"),
        ];
        assert_eq!(said, expected.map(|(a, b, c)| (a, b, c.to_owned())));
        assert_eq!(
            result_label(Language::Fr, &rows[1]),
            "Micro, son en retard de 412 ms, Décalage proposé −424 ms"
        );
    }

    #[test]
    fn a_track_that_is_off_is_left_out_and_a_missing_measure_says_what_to_do() {
        let nothing = Calibration {
            tracks: Vec::new(),
            mix_ms: None,
            microphone_ms: None,
            game_ms: None,
            apps: Vec::new(),
        };
        let mut audio = AudioSettings {
            desktop_excludes_palaclips: false,
            ..AudioSettings::default()
        };
        let measured = |audio: &AudioSettings| -> Vec<String> {
            let rows = result_rows(Language::Fr, &nothing, audio);
            rows.into_iter().map(|row| row.measured).collect()
        };
        assert_eq!(
            measured(&audio),
            [
                "non mesuré",
                "non mesuré : au casque, colle un écouteur contre le micro puis recalibre",
                "référence non mesurée : recalibre",
            ]
        );
        audio.record_full_mix = false;
        audio.record_microphone = false;
        assert_eq!(measured(&audio).len(), 1);
    }

    #[test]
    fn only_the_proposed_offsets_change() {
        let next = with_proposals(&audio(), &calibration());
        assert_eq!(next.full_mix_sync_offset_ms, 7);
        assert_eq!(next.microphone_sync_offset_ms, -424);
        assert_eq!(next.game_sync_offset_ms, 0);
        assert_eq!(next.app_tracks[0].sync_offset_ms, 12);
        assert_eq!(next.app_tracks[1].sync_offset_ms, 40);
    }

    #[test]
    fn giving_up_a_new_calibration_shows_the_last_result_again() {
        let mut assistant = Assistant::default();
        assistant.ask();
        assert_eq!(assistant.phase(), Phase::Confirm);
        assistant.give_up();
        assert_eq!(assistant.phase(), Phase::Idle);
        assert!(assistant.start());
        assert!(!assistant.start(), "one calibration at a time");
        assistant.ask();
        assert!(assistant.is_running());
        assistant.finished(Ok(calibration()));
        assert_eq!(assistant.phase(), Phase::Done);
        assert_eq!(assistant.button_key(), "settings.calibration.recalibrate");
        assistant.ask();
        assert!(!assistant.can_ask(false));
        assistant.give_up();
        assert_eq!(assistant.phase(), Phase::Done);
    }

    #[test]
    fn a_step_waits_for_its_turn_and_for_the_change_that_waits() {
        let mut assistant = Assistant::default();
        let proposed = result_rows(Language::Fr, &calibration(), &audio());
        let mut nothing = proposed.clone();
        nothing.iter_mut().for_each(|row| row.proposed = None);
        let can = |assistant: &Assistant, waits| {
            [
                assistant.can_ask(waits),
                assistant.can_start(waits),
                assistant.can_apply(waits, &proposed),
            ]
        };
        assert_eq!(can(&assistant, false), [true, false, false]);
        assistant.ask();
        assert_eq!(can(&assistant, false), [false, true, false]);
        assert_eq!(can(&assistant, true), [false; 3]);
        assistant.start();
        assert_eq!(can(&assistant, false), [false; 3]);
        assistant.finished(Ok(calibration()));
        assert_eq!(can(&assistant, false), [true, false, true]);
        assert_eq!(can(&assistant, true), [false; 3]);
        assert!(!assistant.can_apply(false, &nothing));
    }

    #[test]
    fn a_new_window_takes_over_what_the_last_one_left() {
        let mut assistant = Assistant::default();
        assistant.resume(false, None);
        assert_eq!(assistant.phase(), Phase::Idle);
        assistant.resume(false, Some(calibration()));
        assert_eq!(assistant.phase(), Phase::Done);
        assistant.ask();
        assistant.resume(false, Some(calibration()));
        assert_eq!(assistant.phase(), Phase::Confirm, "it has it already");

        let mut measuring = Assistant::default();
        measuring.resume(true, Some(calibration()));
        assert!(measuring.is_running() && measuring.result().is_some());
    }

    #[test]
    fn a_result_applied_or_ignored_does_not_come_back() {
        let mut assistant = Assistant::default();
        assistant.start();
        assistant.finished(Ok(calibration()));
        assistant.close();
        assert_eq!(assistant.phase(), Phase::Idle);
        assert_eq!(assistant.button_key(), "settings.calibration.recalibrate");
        assistant.ask();
        assistant.give_up();
        assert_eq!(assistant.phase(), Phase::Idle);
        assert!(assistant.result().is_none());
    }

    #[test]
    fn a_calibration_that_fails_says_why_until_the_next_one() {
        let mut assistant = Assistant::default();
        assistant.start();
        assistant.finished(Err(Localized::new("calibration_failed")));
        assert_eq!(assistant.phase(), Phase::Idle);
        assert!(assistant.error().is_some());
        assert_eq!(assistant.button_key(), "settings.calibration.calibrate");
        assistant.ask();
        assert!(assistant.error().is_none());
        assistant.finished(Err(Localized::new("calibration_failed")));
        assistant.finished(Ok(calibration()));
        assert!(assistant.error().is_none());
    }

    #[test]
    fn a_new_calibration_that_fails_leaves_the_last_result_to_be_applied() {
        let mut assistant = Assistant::default();
        assistant.finished(Ok(calibration()));
        assistant.ask();
        assistant.start();
        assistant.finished(Err(Localized::new("calibration_failed")));
        assert_eq!(assistant.phase(), Phase::Done);
        assert!(assistant.result().is_some() && assistant.error().is_some());
        assistant.close();
        assert_eq!(assistant.phase(), Phase::Idle);
    }
}

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use palaclips_engine::chime::Sound;
use palaclips_engine::events::{EngineEvent, EngineState, Localized, SaveOrigin, Severity};

use crate::AppCore;
use crate::i18n;
use crate::notice::Opens;
use crate::status::{CLIP_NOT_LISTED, REPLAY_ARM_FAILED, REPLAY_NOT_DISARMED, alert};
use crate::view::format::clock;

// Nobody looks at the app when these come: after an accepted action, or as it starts with Windows.
fn failure_title(code: &str) -> Option<&'static str> {
    match code {
        "clip_save_failed" => Some("toast.clipNotSaved"),
        "recording_not_recovered" | "recordings_not_recovered" | "recordings_unreadable" => {
            Some("toast.recordingNotRecovered")
        }
        REPLAY_ARM_FAILED | REPLAY_NOT_DISARMED | "calibration_running" => {
            Some("toast.actionFailed")
        }
        _ => None,
    }
}

// What a cut of the capture says at once, from the worst to the least.
const CUT: [(&str, &str); 4] = [
    ("recording_failed", "toast.recordingStopped"),
    ("replay_stopped", "toast.replayStopped"),
    ("clip_cut_short", "toast.clipCutShort"),
    ("encoder_reset", "toast.captureInterrupted"),
];
// The end of a game is no failure.
const EXPECTED: &str = "captured_window_closed";
const ONE_CUT: Duration = Duration::from_secs(1);

impl AppCore {
    pub(crate) fn react(self: &Arc<Self>, event: &EngineEvent) {
        match event {
            EngineEvent::StateChanged { state } => self.state_changed(*state),
            EngineEvent::PostRoll { ends_in_secs } => self.post_roll_changed(*ends_in_secs),
            EngineEvent::GameNamed { exe_name, name } => self.remember_game(exe_name, name),
            EngineEvent::ClipSaved {
                path,
                duration_secs,
                origin,
                ..
            } => self.clip_saved(Path::new(path), *duration_secs, *origin),
            EngineEvent::Alert { text, .. } if CUT.iter().any(|(code, _)| *code == text.code) => {
                self.part_of_a_cut(text, ONE_CUT);
            }
            EngineEvent::Alert { text, .. } => {
                if let Some(title) = failure_title(text.code) {
                    self.tell_failure(title, i18n::render(self.language(), text));
                }
            }
            _ => {}
        }
    }

    fn part_of_a_cut(self: &Arc<Self>, text: &Localized, wait: Duration) {
        let first = self.cut.lock().is_ok_and(|mut cut| {
            cut.push(text.clone());
            cut.len() == 1
        });
        if !first {
            return;
        }
        let core = Arc::downgrade(self);
        let waiting = std::thread::Builder::new()
            .name("palaclips-cut".into())
            .spawn(move || {
                std::thread::sleep(wait);
                if let Some(core) = core.upgrade() {
                    core.tell_the_cut();
                }
            });
        if waiting.is_err() {
            self.tell_the_cut();
        }
    }

    pub(crate) fn tell_the_cut(&self) {
        let Ok(cut) = self.cut.lock().map(|mut cut| std::mem::take(&mut *cut)) else {
            return;
        };
        let language = self.language();
        let told: Vec<(&str, String)> = CUT
            .iter()
            .filter_map(|(code, title)| {
                let text = cut.iter().find(|text| text.code == *code)?;
                Some((*title, i18n::render(language, text)))
            })
            .collect();
        let Some((title, _)) = told.first() else {
            return;
        };
        let bodies: Vec<&str> = told.iter().map(|(_, body)| body.as_str()).collect();
        let body = bodies.join("\n");
        let expected = |text: &Localized| {
            let reason = text.params.get("reason");
            reason.is_some_and(|reason| reason["code"] == EXPECTED)
        };
        if cut.iter().all(expected) {
            self.tell_quietly(title, body);
        } else {
            self.tell_failure(title, body);
        }
    }

    fn state_changed(&self, state: EngineState) {
        let was_recording = self.state() == EngineState::Recording;
        let recording = state == EngineState::Recording;
        if was_recording != recording {
            self.chime(if recording {
                Sound::RecordingStarted
            } else {
                Sound::RecordingStopped
            });
        }
    }

    fn post_roll_changed(&self, ends_in_secs: Option<f64>) {
        let Some(seconds) = ends_in_secs else {
            return;
        };
        self.chime(Sound::Saved);
        self.confirm(
            "toast.clipInProgress",
            i18n::phrase(
                self.language(),
                "toast.clipInProgressBody",
                &[("seconds", (seconds.round() as u64).into())],
            ),
            Opens::Status,
            Vec::new(),
        );
    }

    fn remember_game(&self, exe_name: &str, name: &str) {
        let saved = self.update(|settings| {
            settings
                .engine
                .storage
                .game_names
                .insert(exe_name.to_owned(), name.to_owned());
        });
        if let Err(error) = saved {
            tracing::warn!(%error, "game name not saved");
        }
    }

    fn clip_saved(&self, path: &Path, duration_secs: f64, origin: SaveOrigin) {
        if let Some(reason) = self.why_not_listed(path) {
            let name = path.file_name().map(|name| name.to_string_lossy());
            let text = Localized::new(CLIP_NOT_LISTED)
                .with("name", name)
                .with("reason", reason);
            self.publish(alert(Severity::Warning, text));
        }
        match origin {
            SaveOrigin::Replay => self.chime(Sound::Saved),
            SaveOrigin::PostRoll => self.chime(Sound::ClipFinished),
            SaveOrigin::Recording => {}
        }
        let game = path
            .parent()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let title = match origin {
            SaveOrigin::Recording => "toast.recordingSaved",
            SaveOrigin::Replay | SaveOrigin::PostRoll => "toast.clipSaved",
        };
        self.confirm(
            title,
            format!("{game} · {}", clock(duration_secs.round())),
            Opens::Clip(path.to_string_lossy().into_owned()),
            vec![path.to_path_buf()],
        );
    }

    fn why_not_listed(&self, path: &Path) -> Option<Localized> {
        let listed = self
            .index_changes(&[PathBuf::from(path)])
            .and_then(|()| self.with_library(|library| library.contains(path)));
        // A library that loads will find the clip, and one that failed has its own alert.
        if !self.library_is_ready() {
            return None;
        }
        match listed {
            Ok(false) if path.exists() => Some(Localized::new("clip_not_indexed")),
            Ok(_) => None,
            Err(reason) => Some(reason),
        }
    }

    pub(crate) fn chime(&self, sound: Sound) {
        if self.feedback().sound {
            self.shell.play(sound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Feedback;
    use crate::testing::{TestApp, wait_until};
    use crate::tray::{TrayAction, TrayEntry, TrayLook};

    fn state(state: EngineState) -> EngineEvent {
        EngineEvent::StateChanged { state }
    }

    fn saved(path: &Path, origin: SaveOrigin) -> EngineEvent {
        EngineEvent::ClipSaved {
            path: path.to_string_lossy().into_owned(),
            duration_secs: 75.4,
            save_latency_ms: 20,
            thumbnail: None,
            origin,
        }
    }

    fn silence(app: &TestApp) {
        app.core
            .update(|settings| {
                settings.feedback = Feedback {
                    sound: false,
                    toast: false,
                };
            })
            .expect("settings");
    }

    fn quiet(name: &str) -> TestApp {
        let app = TestApp::new(name);
        silence(&app);
        app
    }

    #[test]
    fn a_recording_chimes_once_when_it_starts_and_once_when_it_stops() {
        let app = TestApp::new("recording-chime");
        app.core.receive(state(EngineState::ReplayArmed));
        assert!(app.shell.sounds().is_empty());
        app.core.receive(state(EngineState::Recording));
        app.core.receive(state(EngineState::Recording));
        app.core.receive(state(EngineState::ReplayArmed));
        assert_eq!(
            app.shell.sounds(),
            [Sound::RecordingStarted, Sound::RecordingStopped]
        );
        let looks: Vec<TrayLook> = app.shell.trays().iter().map(|tray| tray.look).collect();
        assert_eq!(
            looks,
            [
                TrayLook::Disarmed,
                TrayLook::Armed,
                TrayLook::Recording,
                TrayLook::Armed
            ]
        );
    }

    #[test]
    fn a_saved_clip_is_listed_and_announced_with_its_game_and_length() {
        let app = TestApp::new("saved-clip");
        app.core.open_library().expect("library");
        let clip = app.clip("saved");
        app.core.receive(saved(&clip, SaveOrigin::Replay));
        assert_eq!(app.core.clip_games().expect("games"), ["Jeu"]);
        assert_eq!(app.shell.sounds(), [Sound::Saved]);
        assert_eq!(
            app.shell.toasts(),
            [("Clip sauvegardé".to_owned(), "Jeu · 01:15".to_owned())]
        );
        let notice = app.shell.notices().remove(0);
        assert_eq!(
            notice.opens,
            Opens::Clip(clip.to_string_lossy().into_owned())
        );
        assert_eq!(notice.copy.expect("button").paths, [clip]);
    }

    #[test]
    fn a_saved_recording_is_not_called_a_clip() {
        let app = TestApp::new("saved-recording");
        let path = app.clip("recording");
        app.core.receive(saved(&path, SaveOrigin::Recording));
        app.core.receive(saved(&path, SaveOrigin::PostRoll));
        let titles: Vec<String> = app.shell.toasts().into_iter().map(|told| told.0).collect();
        assert_eq!(titles, ["Enregistrement sauvegardé", "Clip sauvegardé"]);
    }

    #[test]
    fn the_length_of_a_clip_is_announced_to_the_nearest_second() {
        let app = TestApp::new("clip-length");
        let path = app.clip("length");
        for (secs, shown) in [(29.97, "Jeu · 00:30"), (4500.0, "Jeu · 1:15:00")] {
            let mut event = saved(&path, SaveOrigin::Recording);
            if let EngineEvent::ClipSaved { duration_secs, .. } = &mut event {
                *duration_secs = secs;
            }
            app.core.receive(event);
            assert_eq!(app.shell.toasts().last().expect("toast").1, shown);
        }
    }

    #[test]
    fn a_saved_clip_the_library_cannot_list_is_announced() {
        let app = TestApp::new("not-listed");
        app.core.open_library().expect("library");
        let clip = app.clip("not-listed");
        app.break_library();
        app.core.receive(saved(&clip, SaveOrigin::Replay));
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts[0].text.code, "clip_not_listed");
        assert_eq!(alerts[0].text.params["name"], "app-core-not-listed.mp4");
        assert_eq!(alerts[0].text.params["reason"]["code"], "library_failed");
    }

    #[test]
    fn a_saved_clip_that_stays_out_of_the_library_is_announced() {
        let app = TestApp::new("left-out");
        app.core.open_library().expect("library");
        app.stop_watching();
        let clip = app.clip("left-out");
        std::fs::write(&clip, b"not a video").expect("write");
        app.core.receive(saved(&clip, SaveOrigin::Replay));
        let alerts = app.core.status().expect("status").alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(
            i18n::render(crate::i18n::Language::Fr, &alerts[0].text),
            "« app-core-left-out.mp4 » est enregistré dans le dossier des clips, mais la galerie ne \
             peut pas l'afficher : la vidéo est illisible ou hors du dossier des clips."
        );
    }

    #[test]
    fn a_library_already_out_of_order_is_announced_once() {
        let app = TestApp::new("already-failed");
        let clip = app.clip("already-failed");
        app.core.open_library().expect("library");
        app.lose_clips_dir();
        app.core.check_clips_folder();
        app.core.receive(saved(&clip, SaveOrigin::Replay));
        let alerts = app.core.status().expect("status").alerts;
        let codes: Vec<&str> = alerts.iter().map(|alert| alert.text.code).collect();
        assert_eq!(codes, ["clips_folder_unreachable"]);
    }

    #[test]
    fn each_way_of_saving_has_its_own_sound() {
        let app = TestApp::new("save-sounds");
        let clip = app.clip("sounds");
        app.core.receive(saved(&clip, SaveOrigin::PostRoll));
        app.core.receive(saved(&clip, SaveOrigin::Recording));
        assert_eq!(app.shell.sounds(), [Sound::ClipFinished]);
    }

    #[test]
    fn a_clip_still_being_filled_shows_in_the_tray_until_it_ends() {
        let app = TestApp::new("post-roll");
        let offers_to_finish = || {
            let tray = app.shell.trays().pop().expect("tray");
            let finish = |entry: &TrayEntry| {
                matches!(
                    entry,
                    TrayEntry::Item {
                        action: TrayAction::Finish,
                        ..
                    }
                )
            };
            tray.entries.iter().any(finish)
        };
        app.core.receive(EngineEvent::PostRoll {
            ends_in_secs: Some(14.6),
        });
        assert!(offers_to_finish());
        assert_eq!(
            app.shell.toasts(),
            [("Clip en cours".to_owned(), "+15 s".to_owned())]
        );
        app.core
            .receive(EngineEvent::PostRoll { ends_in_secs: None });
        assert!(!offers_to_finish());
        assert_eq!(app.shell.toasts().len(), 1);
    }

    #[test]
    fn confirmations_stay_quiet_when_turned_off() {
        let app = quiet("quiet");
        app.core.receive(state(EngineState::Recording));
        app.core
            .receive(saved(&app.clip("quiet"), SaveOrigin::Replay));
        assert!(app.shell.sounds().is_empty());
        assert!(app.shell.toasts().is_empty());
    }

    #[test]
    fn a_failure_is_seen_and_heard_with_confirmations_turned_off() {
        for code in [
            "clip_save_failed",
            "replay_arm_failed",
            "clip_cut_short",
            "recording_failed",
            "replay_stopped",
            "encoder_reset",
            "recording_not_recovered",
            "recordings_not_recovered",
            "recordings_unreadable",
        ] {
            let app = quiet(&format!("quiet-failure-{code}"));
            fails(&app, code);
            app.core.tell_the_cut();
            assert_eq!(app.shell.toasts().len(), 1, "{code}");
            assert_eq!(app.shell.sounds(), [Sound::Failed], "{code}");
        }
    }

    #[test]
    fn saving_while_the_replay_is_disarmed_is_seen_and_heard() {
        let app = TestApp::with_engine("quiet-disarmed");
        silence(&app);
        app.core.run(crate::actions::Action::Save).expect("asked");
        wait_until(|| !app.shell.toasts().is_empty());
        let [(title, body)] = &app.shell.toasts()[..] else {
            panic!("{:?}", app.shell.toasts());
        };
        assert_eq!(title, "Clip non sauvegardé");
        assert!(body.contains("le replay n'est pas armé"), "{body}");
        assert_eq!(app.shell.sounds(), [Sound::Failed]);
    }

    fn fails(app: &TestApp, code: &'static str) {
        let text = Localized::new(code).with("reason", Localized::new("disk_full"));
        app.core.receive(alert(Severity::Error, text));
    }

    #[test]
    fn a_failure_that_comes_after_the_action_is_announced() {
        for (code, title) in [
            ("clip_save_failed", "Clip non sauvegardé"),
            ("replay_arm_failed", "Action impossible"),
            ("replay_not_disarmed", "Action impossible"),
            ("clip_cut_short", "Clip interrompu"),
            ("recording_failed", "Enregistrement arrêté"),
            ("replay_stopped", "Replay arrêté"),
            ("encoder_reset", "Capture interrompue"),
        ] {
            let app = TestApp::new(&format!("late-failure-{code}"));
            fails(&app, "disk_almost_full");
            fails(&app, code);
            app.core.tell_the_cut();
            let [(said, body)] = &app.shell.toasts()[..] else {
                panic!("{code}: {:?}", app.shell.toasts());
            };
            assert_eq!(said, title);
            assert_eq!(app.shell.notices()[0].opens, Opens::Status);
            assert_eq!(app.shell.notices()[0].copy, None);
            assert!(body.contains("le disque des clips est plein"), "{body}");
        }
    }

    // Longer than any test: only what the test asks for tells the cut.
    const NEVER: Duration = Duration::from_secs(3_600);

    #[test]
    fn a_cut_is_announced_once_whatever_it_ended() {
        let app = TestApp::new("one-cut");
        let cut = [
            "encoder_reset",
            "clip_cut_short",
            "replay_stopped",
            "recording_failed",
        ];
        let ends = |code, wait| {
            let text = Localized::new(code).with("reason", Localized::new("disk_full"));
            app.core.part_of_a_cut(&text, wait);
        };
        for code in cut {
            ends(code, NEVER);
        }
        app.core.tell_the_cut();
        let [(title, body)] = &app.shell.toasts()[..] else {
            panic!("{:?}", app.shell.toasts());
        };
        assert_eq!(title, "Enregistrement arrêté");
        let told: Vec<&str> = body.lines().collect();
        assert_eq!(told.len(), 4, "{body}");
        assert!(told[0].starts_with("Enregistrement arrêté"));
        assert!(told[1].starts_with("Le replay s'est arrêté"));
        assert!(told[2].starts_with("Clip arrêté avant la fin"));
        assert!(told[3].starts_with("Capture interrompue"));

        ends("replay_stopped", Duration::ZERO);
        wait_until(|| app.shell.toasts().len() == 2);
        assert_eq!(app.shell.toasts()[1].0, "Replay arrêté");
    }

    #[test]
    fn the_end_of_a_game_is_seen_without_the_sound_of_a_failure() {
        let ends = |app: &TestApp, code, reason| {
            let text = Localized::new(code).with("reason", Localized::new(reason));
            app.core.part_of_a_cut(&text, NEVER);
        };
        let app = TestApp::new("game-over");
        ends(&app, "clip_cut_short", EXPECTED);
        ends(&app, "replay_stopped", EXPECTED);
        app.core.tell_the_cut();
        let [(title, body)] = &app.shell.toasts()[..] else {
            panic!("{:?}", app.shell.toasts());
        };
        assert_eq!(title, "Replay arrêté");
        assert!(body.contains("la fenêtre capturée a été fermée"), "{body}");
        assert!(app.shell.sounds().is_empty());

        ends(&app, "clip_cut_short", EXPECTED);
        ends(&app, "recording_failed", "disk_full");
        app.core.tell_the_cut();
        assert_eq!(app.shell.sounds(), [Sound::Failed]);
    }

    #[test]
    fn a_save_refused_by_a_calibration_is_heard() {
        let app = TestApp::new("failure-calibration");
        app.receive(EngineEvent::Alert {
            severity: Severity::Info,
            text: Localized::new("calibration_running"),
            message: String::new(),
        });
        assert_eq!(app.shell.toasts()[0].0, "Action impossible");
        assert_eq!(app.shell.sounds(), [Sound::Failed]);
    }

    #[test]
    fn a_failure_met_while_quitting_is_still_announced() {
        let app = TestApp::new("failure-quitting");
        fails(&app, "recording_failed");
        app.core.shutdown();
        assert_eq!(app.shell.toasts().len(), 1);
    }

    #[test]
    fn the_name_of_a_game_is_kept_in_the_settings() {
        let app = TestApp::new("game-name");
        app.core.receive(EngineEvent::GameNamed {
            exe_name: "jeu.exe".into(),
            name: "Mon jeu".into(),
        });
        let reloaded = crate::settings::load(&app.dir.join("settings.json")).settings;
        assert_eq!(reloaded.engine.storage.game_names["jeu.exe"], "Mon jeu");
        assert!(matches!(
            app.shell.events()[0],
            crate::AppEvent::ConfigChanged(_)
        ));
    }
}

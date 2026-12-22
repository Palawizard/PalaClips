use std::path::{Path, PathBuf};

use palaclips_engine::chime::Sound;
use palaclips_engine::events::{EngineEvent, EngineState, Localized, SaveOrigin, Severity};

use crate::AppCore;
use crate::i18n;
use crate::shell::TrayState;
use crate::status::alert;
use crate::view::format::clock;

// These failures come after the action was accepted, often while a game hides the window.
fn failure_title(code: &str) -> Option<&'static str> {
    match code {
        "clip_save_failed" => Some("toast.clipNotSaved"),
        "clip_cut_short" => Some("toast.clipCutShort"),
        "recording_failed" => Some("toast.recordingStopped"),
        "replay_stopped" => Some("toast.replayStopped"),
        "encoder_reset" => Some("toast.captureInterrupted"),
        "replay_arm_failed" => Some("toast.actionFailed"),
        _ => None,
    }
}

impl AppCore {
    pub(crate) fn react(&self, event: &EngineEvent) {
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
            EngineEvent::Alert { text, .. } => {
                if let Some(title) = failure_title(text.code) {
                    self.toast(title, &i18n::render(self.language(), text));
                }
            }
            _ => {}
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
        let tray = TrayState {
            recording,
            ..self.tray_state()
        };
        self.shell.refresh_tray_menu(self.language(), tray);
        self.shell.refresh_tray_icon(recording);
    }

    fn post_roll_changed(&self, ends_in_secs: Option<f64>) {
        let language = self.language();
        let tray = TrayState {
            clip_in_progress: ends_in_secs.is_some(),
            ..self.tray_state()
        };
        self.shell.refresh_tray_menu(language, tray);
        let Some(seconds) = ends_in_secs else {
            return;
        };
        self.chime(Sound::Saved);
        self.toast(
            "toast.clipInProgress",
            &i18n::phrase(
                language,
                "toast.clipInProgressBody",
                &[("seconds", (seconds.round() as u64).into())],
            ),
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
            tracing::warn!(%error, "nom de jeu non enregistré");
        }
    }

    fn clip_saved(&self, path: &Path, duration_secs: f64, origin: SaveOrigin) {
        if let Some(reason) = self.why_not_listed(path) {
            let name = path.file_name().map(|name| name.to_string_lossy());
            let text = Localized::new("clip_not_listed")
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
        self.toast(
            "toast.clipSaved",
            &format!("{game} · {}", clock(duration_secs.round())),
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

    fn chime(&self, sound: Sound) {
        if self.feedback().sound {
            self.shell.play(sound);
        }
    }

    pub(crate) fn toast(&self, title: &str, body: &str) {
        if self.feedback().toast {
            self.shell.toast(&i18n::text(self.language(), title), body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Feedback;
    use crate::testing::TestApp;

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

    #[test]
    fn a_recording_chimes_once_when_it_starts_and_once_when_it_stops() {
        let app = TestApp::new("recording-chime");
        app.core.receive(state(EngineState::ReplayArmed));
        assert!(app.shell.sounds().is_empty());
        app.core.receive(state(EngineState::Recording));
        app.core.receive(state(EngineState::Recording));
        assert_eq!(app.shell.last_tray().map(|tray| tray.recording), Some(true));
        app.core.receive(state(EngineState::ReplayArmed));
        assert_eq!(
            app.shell.sounds(),
            [Sound::RecordingStarted, Sound::RecordingStopped]
        );
        assert_eq!(app.shell.last_tray(), Some(TrayState::default()));
        assert_eq!(app.shell.icons(), [false, true, true, false]);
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
        *app.core.library_watch.lock().expect("watch") = None;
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
        app.core.receive(EngineEvent::PostRoll {
            ends_in_secs: Some(14.6),
        });
        assert_eq!(
            app.shell.last_tray().map(|tray| tray.clip_in_progress),
            Some(true)
        );
        assert_eq!(
            app.shell.toasts(),
            [("Clip en cours".to_owned(), "+15 s".to_owned())]
        );
        app.core
            .receive(EngineEvent::PostRoll { ends_in_secs: None });
        assert_eq!(app.shell.last_tray(), Some(TrayState::default()));
        assert_eq!(app.shell.toasts().len(), 1);
    }

    #[test]
    fn sounds_and_notifications_stay_quiet_when_turned_off() {
        let app = TestApp::new("quiet");
        app.core
            .update(|settings| {
                settings.feedback = Feedback {
                    sound: false,
                    toast: false,
                };
            })
            .expect("settings");
        app.core.receive(state(EngineState::Recording));
        app.core
            .receive(saved(&app.clip("quiet"), SaveOrigin::Replay));
        app.core.receive(crate::status::alert(
            palaclips_engine::events::Severity::Error,
            Localized::new("clip_save_failed"),
        ));
        assert!(app.shell.sounds().is_empty());
        assert!(app.shell.toasts().is_empty());
    }

    #[test]
    fn a_failure_that_comes_after_the_action_is_announced() {
        let app = TestApp::new("late-failure");
        for code in [
            "clip_save_failed",
            "clip_cut_short",
            "recording_failed",
            "replay_stopped",
            "replay_arm_failed",
            "encoder_reset",
            "disk_almost_full",
        ] {
            let text = Localized::new(code).with("reason", Localized::new("disk_full"));
            app.core.receive(alert(Severity::Error, text));
        }
        let toasts = app.shell.toasts();
        let titles: Vec<&str> = toasts.iter().map(|(title, _)| title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Clip non sauvegardé",
                "Clip interrompu",
                "Enregistrement arrêté",
                "Replay arrêté",
                "Action impossible",
                "Capture interrompue"
            ]
        );
        for (_, body) in toasts {
            assert!(body.contains("le disque des clips est plein"), "{body}");
        }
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

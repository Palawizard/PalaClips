use super::control::Core;
use super::pipeline::Pipeline;
use crate::clock::{HNS_PER_SECOND, Hns};
use crate::error::EngineError;
use crate::events::{EngineEvent, Localized, Severity, tell};
use crate::games;

impl Core {
    pub(super) fn replay_not_saved(&self, error: &EngineError) {
        tracing::warn!(%error, "sauvegarde du replay impossible");
        self.alert(
            Severity::Warning,
            Localized::new("clip_save_failed").with("reason", error.localized()),
            format!("Clip non sauvegardé : {error}."),
        );
    }

    pub(super) fn save_replay(&mut self) {
        let requested = Hns::now();
        let after = Hns(i64::from(self.config.replay.after_secs) * HNS_PER_SECOND);
        if let Some(pipeline) = self.pipeline.as_mut()
            && let Some(until) = pipeline.extend_post_roll(requested + after)
        {
            tracing::info!(after_s = after.as_secs_f64(), "clip en cours prolongé");
            self.emit(EngineEvent::PostRoll {
                ends_in_secs: Some((until - requested).as_secs_f64()),
            });
            return;
        }
        let exe_name = self.pipeline.as_ref().and_then(Pipeline::game_exe);
        let game = self.game_name(exe_name.as_deref());
        let result = match self.pipeline.as_mut() {
            Some(pipeline) if after > Hns::ZERO => pipeline
                .start_post_roll(requested + after, &game, &self.config, &self.events)
                .map(|()| {
                    tell(
                        &self.events,
                        EngineEvent::PostRoll {
                            ends_in_secs: Some(after.as_secs_f64()),
                        },
                    );
                }),
            Some(pipeline) => pipeline
                .save(requested, &game, &self.config, &self.events)
                .map(|save| self.keep_save(save)),
            None => Err(EngineError::ReplayNotArmed),
        };
        match result {
            Ok(()) => {}
            Err(EngineError::ClipTooShort) => {
                tracing::info!("sauvegarde ignorée : moins de 3 s de plus en mémoire");
                self.alert(
                    Severity::Info,
                    EngineError::ClipTooShort.localized(),
                    "Rien de nouveau à sauvegarder : moins de 3 s de plus en mémoire.".into(),
                );
            }
            Err(error) => {
                self.replay_not_saved(&error);
            }
        }
    }

    pub(super) fn game_name(&mut self, exe_name: Option<&str>) -> String {
        let Some(exe_name) = exe_name else {
            return self.config.audio.desktop_name().to_owned();
        };
        let key = exe_name.to_lowercase();
        if let Some(name) = self.config.storage.game_names.get(&key) {
            return name.clone();
        }
        let resolved = games::resolve(exe_name);
        if resolved.from_metadata_lookup {
            tracing::info!(exe = %exe_name, name = %resolved.name, "nom de jeu choisi");
            self.config
                .storage
                .game_names
                .insert(key.clone(), resolved.name.clone());
            self.emit(EngineEvent::GameNamed {
                exe_name: key,
                name: resolved.name.clone(),
            });
        }
        resolved.name
    }
}

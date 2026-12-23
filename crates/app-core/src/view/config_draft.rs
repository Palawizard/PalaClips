use palaclips_engine::config::EngineConfig;
use palaclips_engine::engine::needs_restart;
use serde_json::Value;

use super::config_patch::config_patch;
use super::leave_guard::PendingChange;
use crate::settings::{merge_patch, patched};

#[derive(Debug, Default)]
pub struct ConfigDraft {
    patch: Option<Value>,
    sending: Option<Value>,
    sent: u64,
    saving: u32,
    applied_alone: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Save {
    pub number: u64,
    pub patch: Value,
    pub after_disarming: bool,
}

impl ConfigDraft {
    pub fn draft(&self, saved: &EngineConfig) -> EngineConfig {
        with_patch(saved, self.patch.as_ref())
    }

    // What was sent is no longer waiting, even before its answer.
    pub fn waits(&self, saved: &EngineConfig, armed: bool) -> bool {
        armed && needs_restart(&self.agreed(saved), &self.draft(saved))
    }

    fn agreed(&self, saved: &EngineConfig) -> EngineConfig {
        with_patch(saved, self.sending.as_ref())
    }

    pub fn pending(
        &self,
        page: &'static str,
        saved: &EngineConfig,
        armed: bool,
        recording: bool,
    ) -> Option<PendingChange> {
        self.waits(saved, armed).then_some(PendingChange {
            page,
            restarts: true,
            recording,
        })
    }

    // A change that restarts a running replay waits for "Apply"; any other is saved at once.
    pub fn change(
        &mut self,
        saved: &EngineConfig,
        next: &EngineConfig,
        armed: bool,
    ) -> Option<Save> {
        self.want(saved, next);
        if armed && needs_restart(&self.agreed(saved), next) {
            return None;
        }
        self.save(false)
    }

    pub fn commit(&mut self, saved: &EngineConfig, next: &EngineConfig) -> Option<Save> {
        self.want(saved, next);
        self.save(false)
    }

    // While a save is under way, the saved settings do not say yet what it changes: undoing it is a change too.
    fn want(&mut self, saved: &EngineConfig, next: &EngineConfig) {
        self.applied_alone = false;
        let shown = self.draft(saved);
        let under_way = self.patch.take().filter(|_| self.saving > 0);
        self.patch = match under_way {
            Some(mut patch) => readable(config_patch(&shown, next)).map(|step| {
                merge_patch(&mut patch, step);
                patch
            }),
            None => readable(config_patch(saved, next)),
        };
    }

    pub fn apply(&mut self) -> Option<Save> {
        self.save(false)
    }

    pub fn cancel(&mut self) {
        self.patch.clone_from(&self.sending);
    }

    pub fn disarmed(&mut self, saved: &EngineConfig) -> Option<Save> {
        if self.saving > 0 || !needs_restart(saved, &self.draft(saved)) {
            return None;
        }
        self.save(true)
    }

    pub fn saved(&mut self, save: &Save, config: &EngineConfig) {
        self.saving = self.saving.saturating_sub(1);
        self.applied_alone = save.after_disarming;
        if self.saving > 0 {
            return;
        }
        let agreed = self.agreed(config);
        // What was not kept is not sent again: only what was changed since the last save waits.
        self.patch = change_between(&agreed, &self.draft(config));
        self.sending = None;
        if change_between(config, &agreed).is_some() {
            tracing::warn!(
                number = save.number,
                "changement non repris par les réglages"
            );
        }
    }

    // What was changed since the last save is kept.
    pub fn failed(&mut self, saved: &EngineConfig) {
        self.saving = self.saving.saturating_sub(1);
        if self.saving > 0 {
            return;
        }
        self.patch = change_between(&self.agreed(saved), &self.draft(saved));
        self.sending = None;
    }

    pub fn forget_the_notice(&mut self) {
        self.applied_alone = false;
    }

    pub fn warning_key(
        &self,
        saved: &EngineConfig,
        armed: bool,
        recording: bool,
    ) -> Option<&'static str> {
        self.waits(saved, armed).then_some(restart_key(recording))
    }

    pub fn notice_key(&self, saved: &EngineConfig, armed: bool) -> Option<&'static str> {
        (self.applied_alone && !self.waits(saved, armed)).then_some("settings.applied")
    }

    fn save(&mut self, after_disarming: bool) -> Option<Save> {
        let patch = self.patch.clone()?;
        self.sending = Some(patch.clone());
        self.saving += 1;
        self.sent += 1;
        Some(Save {
            number: self.sent,
            patch,
            after_disarming,
        })
    }
}

fn with_patch(config: &EngineConfig, patch: Option<&Value>) -> EngineConfig {
    patch
        .and_then(|patch| readable(patched(config, patch.clone())))
        .unwrap_or_else(|| config.clone())
}

fn change_between(before: &EngineConfig, after: &EngineConfig) -> Option<Value> {
    readable(config_patch(before, after))
        .filter(|patch| patch.as_object().is_some_and(|keys| !keys.is_empty()))
}

fn readable<T>(settings: serde_json::Result<T>) -> Option<T> {
    settings
        .inspect_err(
            |error| tracing::error!(%error, "réglages en cours de modification illisibles"),
        )
        .ok()
}

pub fn restart_key(recording: bool) -> &'static str {
    if recording {
        "settings.restartAfterRecording"
    } else {
        "settings.restartWarning"
    }
}

#[cfg(test)]
mod tests;

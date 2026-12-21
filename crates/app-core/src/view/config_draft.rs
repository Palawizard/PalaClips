use palaclips_engine::config::EngineConfig;
use palaclips_engine::engine::needs_restart;
use serde_json::Value;

use super::config_patch::config_patch;
use super::leave_guard::PendingChange;
use crate::settings::patched;

#[derive(Debug, Default)]
pub struct ConfigDraft {
    patch: Option<Value>,
    saving: u32,
    applied_alone: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Save {
    pub patch: Value,
    pub after_disarming: bool,
}

impl ConfigDraft {
    pub fn draft(&self, saved: &EngineConfig) -> EngineConfig {
        self.patch
            .clone()
            .and_then(|patch| patched(saved, patch).ok())
            .unwrap_or_else(|| saved.clone())
    }

    pub fn waits(&self, saved: &EngineConfig, armed: bool) -> bool {
        armed && needs_restart(saved, &self.draft(saved))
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
        self.applied_alone = false;
        self.patch = config_patch(saved, next).ok();
        if armed && needs_restart(saved, next) {
            return None;
        }
        self.save(false)
    }

    pub fn commit(&mut self, saved: &EngineConfig, next: &EngineConfig) -> Option<Save> {
        self.applied_alone = false;
        self.patch = config_patch(saved, next).ok();
        self.save(false)
    }

    pub fn apply(&mut self) -> Option<Save> {
        self.save(false)
    }

    pub fn cancel(&mut self) {
        self.patch = None;
    }

    pub fn disarmed(&mut self, saved: &EngineConfig) -> Option<Save> {
        if self.saving > 0 || !needs_restart(saved, &self.draft(saved)) {
            return None;
        }
        self.save(true)
    }

    pub fn saved(&mut self, save: &Save, config: &EngineConfig) {
        self.saving = self.saving.saturating_sub(1);
        let left = config_patch(config, &self.draft(config)).ok();
        self.patch = left.filter(|patch| patch.as_object().is_some_and(|keys| !keys.is_empty()));
        self.applied_alone = save.after_disarming;
    }

    pub fn failed(&mut self) {
        self.saving = self.saving.saturating_sub(1);
        self.patch = None;
    }

    pub fn applied_alone(&self) -> bool {
        self.applied_alone
    }

    pub fn warning_key(
        &self,
        saved: &EngineConfig,
        armed: bool,
        recording: bool,
    ) -> Option<&'static str> {
        self.waits(saved, armed).then_some(restart_key(recording))
    }

    pub fn notice_key(&self) -> Option<&'static str> {
        self.applied_alone.then_some("settings.applied")
    }

    fn save(&mut self, after_disarming: bool) -> Option<Save> {
        let patch = self.patch.clone()?;
        self.saving += 1;
        Some(Save {
            patch,
            after_disarming,
        })
    }
}

pub fn restart_key(recording: bool) -> &'static str {
    if recording {
        "settings.restartAfterRecording"
    } else {
        "settings.restartWarning"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(config: &EngineConfig, change: impl FnOnce(&mut EngineConfig)) -> EngineConfig {
        let mut next = config.clone();
        change(&mut next);
        next
    }

    fn other_cursor(config: &EngineConfig) -> EngineConfig {
        with(config, |next| {
            next.video.capture_cursor = !next.video.capture_cursor
        })
    }

    fn renamed(config: &EngineConfig) -> EngineConfig {
        with(config, |next| {
            next.audio.microphone_label = Some("Voix".into())
        })
    }

    #[test]
    fn a_change_is_saved_at_once_while_the_replay_is_off() {
        let saved = EngineConfig::default();
        let next = other_cursor(&saved);
        assert!(needs_restart(&saved, &next));
        let mut draft = ConfigDraft::default();
        let save = draft.change(&saved, &next, false).expect("save");
        assert_eq!(patched(&saved, save.patch.clone()).expect("config"), next);
        assert!(!draft.waits(&saved, false));
        draft.saved(&save, &next);
        assert_eq!(draft.draft(&next), next);
        assert!(draft.apply().is_none());
    }

    #[test]
    fn a_change_that_restarts_a_running_replay_waits_for_apply() {
        let saved = EngineConfig::default();
        let next = other_cursor(&saved);
        let mut draft = ConfigDraft::default();
        assert!(draft.change(&saved, &next, true).is_none());
        assert_eq!(draft.draft(&saved), next);
        assert_eq!(
            draft.warning_key(&saved, true, false),
            Some("settings.restartWarning")
        );
        assert_eq!(
            draft.warning_key(&saved, true, true),
            Some("settings.restartAfterRecording")
        );
        assert_eq!(
            draft.pending("nav.capture", &saved, true, true),
            Some(PendingChange {
                page: "nav.capture",
                restarts: true,
                recording: true,
            })
        );
        let save = draft.apply().expect("save");
        draft.saved(&save, &next);
        assert!(draft.pending("nav.capture", &next, true, false).is_none());
        assert!(!draft.applied_alone());
        assert_eq!(draft.warning_key(&next, true, false), None);
        assert_eq!(draft.notice_key(), None);
    }

    #[test]
    fn a_new_name_is_saved_at_once_while_the_replay_runs() {
        let saved = EngineConfig::default();
        let mut draft = ConfigDraft::default();
        assert!(draft.change(&saved, &renamed(&saved), true).is_some());
        assert!(!draft.waits(&saved, true));
    }

    #[test]
    fn a_waiting_change_is_applied_alone_once_the_replay_stops() {
        let saved = EngineConfig::default();
        let next = other_cursor(&saved);
        let mut draft = ConfigDraft::default();
        draft.change(&saved, &next, true);
        let save = draft.disarmed(&saved).expect("save");
        assert!(save.after_disarming);
        assert!(draft.disarmed(&saved).is_none());
        draft.saved(&save, &next);
        assert_eq!(draft.notice_key(), Some("settings.applied"));
        assert!(draft.disarmed(&next).is_none());
    }

    #[test]
    fn nothing_is_applied_at_the_stop_when_nothing_waits() {
        let saved = EngineConfig::default();
        assert!(ConfigDraft::default().disarmed(&saved).is_none());
    }

    #[test]
    fn a_cancelled_or_failed_change_goes_back_to_the_saved_settings() {
        let saved = EngineConfig::default();
        let next = other_cursor(&saved);
        let mut draft = ConfigDraft::default();
        draft.change(&saved, &next, true);
        draft.cancel();
        assert_eq!(draft.draft(&saved), saved);
        draft.change(&saved, &next, true);
        draft.apply().expect("save");
        draft.failed();
        assert_eq!(draft.draft(&saved), saved);
        assert!(!draft.waits(&saved, true));
    }

    #[test]
    fn a_change_made_during_a_save_is_kept() {
        let saved = EngineConfig::default();
        let first = renamed(&saved);
        let mut draft = ConfigDraft::default();
        let save = draft.change(&saved, &first, true).expect("save");
        let second = other_cursor(&first);
        assert!(draft.change(&saved, &second, true).is_none());
        draft.saved(&save, &first);
        assert_eq!(draft.draft(&first), second);
        assert!(draft.waits(&first, true));
    }
}

use palaclips_engine::config::EngineConfig;
use palaclips_engine::engine::needs_restart;
use serde_json::Value;

use super::config_patch::config_patch;
use super::leave_guard::PendingChange;
use crate::settings::{merge_patch, patched};

#[derive(Debug, Default)]
pub struct ConfigDraft {
    patch: Option<Value>,
    // Everything the saves under way change.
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
        self.sending = None;
        self.patch = change_between(config, &self.draft(config));
        // What was just refused in silence would be sent again without end.
        if self.patch.as_ref() == Some(&save.patch) {
            tracing::warn!(
                number = save.number,
                "changement non repris par les réglages"
            );
            self.patch = None;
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

    pub fn notice_key(&self) -> Option<&'static str> {
        self.applied_alone.then_some("settings.applied")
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
mod tests {
    use std::collections::VecDeque;

    use proptest::collection::vec;
    use proptest::prelude::*;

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
    fn a_stop_during_a_save_applies_what_waits_once_it_is_answered() {
        let saved = EngineConfig::default();
        let first = renamed(&saved);
        let mut draft = ConfigDraft::default();
        let save = draft.change(&saved, &first, true).expect("save");
        let second = other_cursor(&first);
        assert!(draft.change(&saved, &second, true).is_none());
        assert!(draft.disarmed(&saved).is_none());
        draft.saved(&save, &first);
        let last = draft.disarmed(&first).expect("save");
        assert!(last.after_disarming && last.number > save.number);
        assert_eq!(patched(&first, last.patch.clone()).expect("config"), second);
        draft.saved(&last, &second);
        assert_eq!(draft.notice_key(), Some("settings.applied"));
        draft.forget_the_notice();
        assert_eq!(draft.notice_key(), None);
    }

    #[test]
    fn a_change_the_settings_do_not_take_is_not_sent_again() {
        let saved = EngineConfig::default();
        let mut draft = ConfigDraft::default();
        let next = other_cursor(&saved);
        let save = draft.change(&saved, &next, false).expect("save");
        draft.saved(&save, &saved);
        assert!(draft.disarmed(&saved).is_none());
        assert_eq!(draft.draft(&saved), saved);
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
        draft.failed(&saved);
        assert_eq!(draft.draft(&saved), saved);
        assert!(!draft.waits(&saved, true));
    }

    #[test]
    fn what_was_sent_can_no_longer_be_applied_nor_cancelled() {
        let saved = EngineConfig::default();
        let next = other_cursor(&saved);
        let mut draft = ConfigDraft::default();
        draft.change(&saved, &next, true);
        let save = draft.apply().expect("save");
        assert!(draft.pending("nav.capture", &saved, true, false).is_none());
        draft.cancel();
        assert_eq!(draft.draft(&saved), next, "it is on its way");
        assert!(draft.change(&saved, &saved, true).is_none());
        assert!(draft.waits(&saved, true), "undoing it restarts the replay");
        draft.cancel();
        draft.saved(&save, &next);
        assert_eq!(draft.draft(&next), next);
        assert!(!draft.waits(&next, true));
    }

    #[test]
    fn a_failed_save_keeps_what_was_changed_after_it() {
        let saved = EngineConfig::default();
        let first = renamed(&saved);
        let mut draft = ConfigDraft::default();
        draft.commit(&saved, &first).expect("save");
        assert!(draft.change(&saved, &other_cursor(&first), true).is_none());
        draft.failed(&saved);
        assert_eq!(draft.draft(&saved), other_cursor(&saved));
        assert!(draft.waits(&saved, true));
    }

    #[test]
    fn a_failed_save_is_made_up_for_by_the_next_one() {
        let saved = EngineConfig::default();
        let both = other_cursor(&renamed(&saved));
        let mut draft = ConfigDraft::default();
        draft.change(&saved, &renamed(&saved), false).expect("save");
        let last = draft.change(&saved, &both, false).expect("save");
        draft.failed(&saved);
        assert_eq!(draft.draft(&saved), both);
        assert_eq!(patched(&saved, last.patch.clone()).expect("config"), both);
        draft.saved(&last, &both);
        assert!(draft.apply().is_none());
    }

    #[derive(Debug, Clone)]
    enum Step {
        Cursor,
        Border,
        Rename(u8),
        Gain(i8),
        Commit,
        Apply,
        Arm(bool),
        Answer,
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            Just(Step::Cursor),
            Just(Step::Border),
            (0..3u8).prop_map(Step::Rename),
            (-2..3i8).prop_map(Step::Gain),
            Just(Step::Commit),
            Just(Step::Apply),
            any::<bool>().prop_map(Step::Arm),
            Just(Step::Answer),
        ]
    }

    #[derive(Default)]
    struct Settings {
        saved: EngineConfig,
        asked: VecDeque<Save>,
        draft: ConfigDraft,
        armed: bool,
    }

    impl Settings {
        fn ask(&mut self, save: Option<Save>) {
            self.asked.extend(save);
        }

        fn answer(&mut self) {
            let Some(save) = self.asked.pop_front() else {
                return;
            };
            self.saved = patched(&self.saved, save.patch.clone()).expect("config");
            self.draft.saved(&save, &self.saved);
            self.stopped();
        }

        fn stopped(&mut self) {
            if !self.armed {
                let save = self.draft.disarmed(&self.saved);
                self.ask(save);
            }
        }

        fn play(&mut self, step: &Step) {
            let mut next = self.draft.draft(&self.saved);
            match step {
                Step::Cursor => next.video.capture_cursor = !next.video.capture_cursor,
                Step::Border => next.video.draw_border = !next.video.draw_border,
                Step::Rename(name) => next.audio.microphone_label = Some(format!("Voix {name}")),
                Step::Gain(gain) => next.audio.microphone_gain_db = f32::from(*gain),
                Step::Commit => {}
                Step::Apply => {
                    let save = self.draft.apply();
                    return self.ask(save);
                }
                Step::Arm(armed) => {
                    self.armed = *armed;
                    return self.stopped();
                }
                Step::Answer => return self.answer(),
            }
            let save = if matches!(step, Step::Commit) {
                self.draft.commit(&self.saved, &next)
            } else {
                self.draft.change(&self.saved, &next, self.armed)
            };
            self.ask(save);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn no_change_is_lost_whatever_the_order_of_the_answers(steps in vec(step(), 0..30)) {
            let mut settings = Settings::default();
            for step in &steps {
                let before = settings.draft.draft(&settings.saved);
                settings.play(step);
                let shown = settings.draft.draft(&settings.saved);
                if matches!(step, Step::Commit | Step::Apply | Step::Arm(_) | Step::Answer) {
                    prop_assert_eq!(shown, before, "only a change moves what is shown");
                }
            }
            let wanted = settings.draft.draft(&settings.saved);
            while !settings.asked.is_empty() {
                settings.answer();
            }
            prop_assert_eq!(&settings.draft.draft(&settings.saved), &wanted);
            settings.play(&Step::Apply);
            while !settings.asked.is_empty() {
                settings.answer();
            }
            prop_assert_eq!(&settings.saved, &wanted);
            prop_assert!(!settings.draft.waits(&settings.saved, true));
        }
    }

    #[test]
    fn a_switch_pressed_twice_in_a_row_ends_where_it_was() {
        let off = EngineConfig::default();
        let on = other_cursor(&off);
        let mut draft = ConfigDraft::default();
        let saves: Vec<Save> = [&on, &off, &on, &off]
            .into_iter()
            .map(|next| draft.change(&off, next, false).expect("save"))
            .collect();
        let mut saved = off.clone();
        for save in &saves {
            saved = patched(&saved, save.patch.clone()).expect("config");
            draft.saved(save, &saved);
            assert_eq!(draft.draft(&saved), off, "the last press is shown");
        }
        assert_eq!(saved, off);
        assert!(draft.apply().is_none());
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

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
    assert_eq!(draft.notice_key(&next, true), None);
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
    assert_eq!(draft.notice_key(&next, false), Some("settings.applied"));
    assert!(draft.disarmed(&next).is_none());
}

#[test]
fn a_change_that_waits_is_told_before_the_one_that_was_applied_alone() {
    let saved = EngineConfig::default();
    let first = other_cursor(&saved);
    let mut draft = ConfigDraft::default();
    draft.change(&saved, &first, true);
    let save = draft.disarmed(&saved).expect("save");
    let mut second = first.clone();
    second.video.draw_border = !first.video.draw_border;
    draft.change(&saved, &second, true);
    draft.saved(&save, &first);
    assert!(draft.warning_key(&first, true, false).is_some());
    assert_eq!(draft.notice_key(&first, true), None);
    assert_eq!(draft.notice_key(&first, false), Some("settings.applied"));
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
    assert_eq!(draft.notice_key(&second, false), Some("settings.applied"));
    draft.forget_the_notice();
    assert_eq!(draft.notice_key(&second, false), None);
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
fn what_the_settings_did_not_take_is_not_sent_with_what_waits() {
    let saved = EngineConfig::default();
    let first = renamed(&saved);
    let mut draft = ConfigDraft::default();
    let save = draft.change(&saved, &first, true).expect("save");
    assert!(draft.change(&saved, &other_cursor(&first), true).is_none());
    draft.saved(&save, &saved);
    assert_eq!(draft.draft(&saved), other_cursor(&saved));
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
    Cancel,
    Arm(bool),
    Answer,
    Refuse,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        Just(Step::Cursor),
        Just(Step::Border),
        (0..3u8).prop_map(Step::Rename),
        (-2..3i8).prop_map(Step::Gain),
        Just(Step::Commit),
        Just(Step::Apply),
        Just(Step::Cancel),
        any::<bool>().prop_map(Step::Arm),
        Just(Step::Answer),
        Just(Step::Refuse),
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

    fn refuse(&mut self) {
        if self.asked.pop_front().is_some() {
            self.draft.failed(&self.saved);
            self.stopped();
        }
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
            Step::Cancel => return self.draft.cancel(),
            Step::Arm(armed) => {
                self.armed = *armed;
                return self.stopped();
            }
            Step::Answer => return self.answer(),
            Step::Refuse => return self.refuse(),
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
            let last_one = settings.asked.len() == 1;
            settings.play(step);
            let shown = settings.draft.draft(&settings.saved);
            if matches!(step, Step::Commit | Step::Apply | Step::Arm(_) | Step::Answer) {
                prop_assert_eq!(&shown, &before, "only a change moves what is shown");
            }
            if matches!(step, Step::Cancel) {
                let sent = settings.asked.iter().map(|save| save.patch.clone());
                let left = sent.fold(settings.saved.clone(), |config, patch| {
                    patched(&config, patch).expect("config")
                });
                prop_assert_eq!(&shown, &left, "only what was sent stays");
            }
            if matches!(step, Step::Refuse) && !last_one {
                prop_assert_eq!(&shown, &before, "the next save holds what was refused");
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

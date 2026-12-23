use palaclips_app_core::hotkeys::HotkeyAction;
use palaclips_app_core::i18n::phrase;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::audio::{device_choices, microphone_choice, with_the_chosen};
use palaclips_app_core::view::onboarding::checks::{CheckRow, CheckState};
use palaclips_app_core::view::onboarding::choices::{
    Answer, Choice, DEFAULT_SAVE_KEYS, Facts, first_stop, lists_microphones,
};
use palaclips_app_core::view::onboarding::summary::{Shortcut, SummaryRow, rows};
use palaclips_app_core::view::onboarding::{Exits, Question, Step};
use palaclips_app_core::view::settings::hotkeys::Saved;
use palaclips_engine::EngineConfig;
use slint::{Global, Model, SharedString};

use crate::ui::{AnswerRow, CheckLine, Onboarding, OnboardingStep, SummaryLine};

use super::OnboardingPage;

impl OnboardingPage {
    pub fn refresh(&self) {
        if !self.is_open() {
            return;
        }
        let config = self.draft.config();
        self.estimate(&config);
        let clips_dir = self.clips_dir();
        self.draw_frame(&config);
        match self.step_shown() {
            Step::Loading => {}
            Step::Checks => self.draw_checks(&clips_dir),
            Step::Question(question) => self.draw_answers(question, &config, &clips_dir),
            Step::Summary => self.draw_summary(&config, &clips_dir),
            Step::Trial => self.trial.draw(),
        }
    }

    fn draw_frame(&self, config: &EngineConfig) {
        let language = self.core.language();
        let blocked = self.with_checks("", |checks| checks.blocked());
        let state = self.state.borrow();
        let (journey, step) = (state.journey, state.journey.step());
        let exits = Exits::new(language, step, state.detailed.is_some(), blocked);
        let shown = Onboarding::get(&self.ui);
        shown.set_step(match step {
            Step::Loading => OnboardingStep::Loading,
            Step::Checks => OnboardingStep::Checks,
            Step::Question(Question::Screen) => OnboardingStep::Screen,
            Step::Question(_) => OnboardingStep::Answers,
            Step::Summary => OnboardingStep::Summary,
            Step::Trial => OnboardingStep::Trial,
        });
        shown.set_title(step.title(language, config).into());
        shown.set_hint(step.hint(language).into());
        let progress = journey.progress(language, config);
        shown.set_progress(progress.unwrap_or_default().into());
        let back = journey.back_label(language, config);
        shown.set_back(back.unwrap_or_default().into());
        shown.set_forward(exits.forward.into());
        shown.set_aside(exits.aside.into());
        shown.set_blocked(blocked);
        self.draft.draw_footer(&self.ui);
    }

    fn draw_checks(&self, clips_dir: &str) {
        let lines = self.with_checks(clips_dir, |checks| checks.rows().map(CheckLine::from));
        self.models.checks.replace(lines.into());
        if self.with_checks("", |checks| checks.blocked()) {
            self.settings.general().draw();
        }
    }

    fn draw_answers(&self, question: Question, config: &EngineConfig, clips_dir: &str) {
        let language = self.core.language();
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let facts = Facts {
            language,
            config,
            clips_dir,
            inputs: &state.inputs,
            estimate: state.estimates.replay.as_ref(),
            folder_refused: state.folder_refused,
        };
        state.choices = facts.choices(question);
        let lit = state.picked.map(|picked| picked.card).or(state.detailed);
        let several = lists_microphones(config, &state.inputs);
        let rows = state
            .choices
            .iter()
            .enumerate()
            .map(|(index, choice)| AnswerRow {
                description: choice.description(language).into(),
                active: lit == Some(index),
                expandable: asks_more(choice.answer, several),
                expanded: state.detailed == Some(index),
                ..row(choice)
            });
        self.models
            .answers
            .update(rows.collect(), |_| (), same_answer);
        let shown = Onboarding::get(&self.ui);
        shown.set_tab_stop(first_stop(&state.choices) as i32);
        let detailed = state.detailed.is_some();
        let (asks_device, asks_keys) = (
            detailed && question == Question::Microphone,
            detailed && question == Question::Hotkey,
        );
        if asks_device {
            let chosen = microphone_choice(&config.audio);
            let offers = device_choices(language, state.inputs.items());
            self.models
                .devices
                .offer(with_the_chosen(language, offers, chosen));
            shown.set_device(self.models.devices.place(chosen));
        }
        shown.set_devices_open(asks_device);
        let unread = state.inputs.error();
        let unread = unread.filter(|_| question == Question::Microphone);
        let unread = unread.map(|error| message(language, error));
        shown.set_devices_error(unread.unwrap_or_default().into());
        if asks_keys {
            self.settings.hotkeys().draw();
        }
        let still = state.refused_over == Some(self.core.hotkeys().save_replay);
        let named = [("keys", DEFAULT_SAVE_KEYS.into())];
        let taken = still.then(|| phrase(language, "onboarding.hotkey.taken", &named));
        shown.set_keys_taken(taken.unwrap_or_default().into());
        shown.set_keys_open(asks_keys);
    }

    pub(super) fn asks_more(&self, answer: Answer) -> bool {
        let several = lists_microphones(&self.draft.config(), &self.state.borrow().inputs);
        asks_more(answer, several)
    }

    fn draw_summary(&self, config: &EngineConfig, clips_dir: &str) {
        let language = self.core.language();
        let state = self.state.borrow();
        let facts = Facts {
            language,
            config,
            clips_dir,
            inputs: &state.inputs,
            estimate: None,
            folder_refused: state.folder_refused,
        };
        let saved = Saved::read(&self.core);
        let shortcut = Shortcut {
            keys: &saved.keys(language, HotkeyAction::SaveReplay),
            taken: saved.unavailable.contains(&HotkeyAction::SaveReplay),
        };
        let lines = rows(&facts, &self.capture.targets(), shortcut);
        let lines: Vec<SummaryLine> = lines.into_iter().map(SummaryLine::from).collect();
        let same = |shown: &SummaryLine, wanted: &SummaryLine| {
            shown.said == wanted.said && shown.edit_label == wanted.edit_label
        };
        self.models.summary.update(lines, |_| (), same);
    }
}

// The answers that ask for a detail before the next question.
fn asks_more(answer: Answer, several_inputs: bool) -> bool {
    match answer {
        Answer::Microphone(records) => records && several_inputs,
        answer => answer == Answer::OtherKeys,
    }
}

fn row(choice: &Choice) -> AnswerRow {
    let keys: Vec<SharedString> = match choice.answer {
        Answer::DefaultKeys => choice.label.split('+').map(Into::into).collect(),
        _ => Vec::new(),
    };
    AnswerRow {
        label: choice.label.as_str().into(),
        keys: keys.as_slice().into(),
        figure: matches!(choice.answer, Answer::Duration(_)),
        detail: choice.detail.as_str().into(),
        recommended: choice.recommended,
        ..AnswerRow::default()
    }
}

// The keys are a list of their own, new each time: what they say is compared.
fn same_answer(shown: &AnswerRow, wanted: &AnswerRow) -> bool {
    let keys = shown.keys.clone();
    let wanted_keys = &wanted.keys;
    keys.iter().eq(wanted_keys.iter())
        && AnswerRow {
            keys,
            ..wanted.clone()
        } == *shown
}

impl From<CheckRow> for CheckLine {
    fn from(row: CheckRow) -> Self {
        Self {
            said: row.said().into(),
            label: row.label.into(),
            detail: row.detail.into(),
            trouble: row.state == CheckState::Trouble,
        }
    }
}

impl From<SummaryRow> for SummaryLine {
    fn from(row: SummaryRow) -> Self {
        let keys: Vec<SharedString> = row.keys.iter().map(Into::into).collect();
        Self {
            said: row.said().into(),
            label: row.label.into(),
            value: row.value.into(),
            keys: keys.as_slice().into(),
            edit_label: row.edit_label.into(),
        }
    }
}

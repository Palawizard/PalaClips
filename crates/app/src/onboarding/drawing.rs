use palaclips_app_core::hotkeys::HotkeyAction;
use palaclips_app_core::i18n::{Language, text};
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::audio::{microphone_choice, microphone_offers};
use palaclips_app_core::view::format::two_sentences;
use palaclips_app_core::view::onboarding::checks::{CheckRow, CheckState};
use palaclips_app_core::view::onboarding::choices::{Answer, Choice, Facts, asks_more, first_stop};
use palaclips_app_core::view::onboarding::summary::{SummaryRow, rows};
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
        let language = self.core.language();
        let lines = self.with_checks(clips_dir, |checks| {
            checks.rows().map(|row| check_line(row, language))
        });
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
            discord: self.core.discord_plan(),
        };
        let choices = facts.choices(question);
        let editing = state.journey.is_editing();
        let shortcut = Saved::read(&self.core).shortcut(language, HotkeyAction::SaveReplay);
        let keys = shortcut.working();
        let given = editing.then(|| facts.given(&choices, keys.as_deref()));
        let given = given.flatten();
        state.choices = choices;
        let lit = state.picked.map(|picked| picked.card).or(state.detailed);
        let lit = lit.or(given);
        let rows = state
            .choices
            .iter()
            .enumerate()
            .map(|(index, choice)| AnswerRow {
                description: described(choice, given == Some(index), language).into(),
                active: lit == Some(index),
                expandable: asks_more(choice.answer, config, &state.inputs),
                expanded: state.detailed == Some(index),
                ..row(choice)
            });
        self.models
            .answers
            .update(rows.collect(), |_| (), same_answer);
        let shown = Onboarding::get(&self.ui);
        shown.set_tab_stop(first_stop(&state.choices, given) as i32);
        let detailed = state.detailed.is_some();
        let (asks_device, asks_keys) = (
            detailed && question == Question::Microphone,
            detailed && question == Question::Hotkey,
        );
        if asks_device {
            let chosen = microphone_choice(&config.audio);
            let offers = microphone_offers(language, &config.audio, &state.inputs);
            self.models.devices.offer(offers);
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
        shown.set_keys_open(asks_keys);
    }

    pub(super) fn asks_more(&self, answer: Answer) -> bool {
        asks_more(answer, &self.draft.config(), &self.state.borrow().inputs)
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
            discord: self.core.discord_plan(),
        };
        let shortcut = Saved::read(&self.core).shortcut(language, HotkeyAction::SaveReplay);
        let lines = rows(&facts, &self.capture.targets(), &shortcut);
        let lines: Vec<SummaryLine> = lines
            .into_iter()
            .map(|row| summary_line(row, language))
            .collect();
        let same = |shown: &SummaryLine, wanted: &SummaryLine| {
            (&shown.said, &shown.edit_label, shown.trouble)
                == (&wanted.said, &wanted.edit_label, wanted.trouble)
        };
        self.models.summary.update(lines, |_| (), same);
    }
}

fn described(choice: &Choice, given: bool, language: Language) -> String {
    let described = choice.description(language);
    if given {
        two_sentences(language, &text(language, "onboarding.given"), &described)
    } else {
        described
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

fn check_line(row: CheckRow, language: Language) -> CheckLine {
    CheckLine {
        said: row.said(language).into(),
        label: row.label.into(),
        detail: row.detail.into(),
        trouble: row.state == CheckState::Trouble,
    }
}

fn summary_line(row: SummaryRow, language: Language) -> SummaryLine {
    let keys: Vec<SharedString> = row.keys.iter().map(Into::into).collect();
    SummaryLine {
        said: row.said(language).into(),
        label: row.label.into(),
        value: row.value.into(),
        keys: keys.as_slice().into(),
        trouble: row.trouble,
        edit_label: row.edit_label.into(),
    }
}

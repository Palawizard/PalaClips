use std::cell::RefCell;
use std::rc::Rc;

use palaclips_app_core::i18n::{render, text};
use palaclips_app_core::view::calibration::{
    Assistant, Phase, proposed_text, result_rows, with_proposals,
};
use palaclips_engine::EngineConfig;
use palaclips_engine::calibrate;
use palaclips_engine::events::Localized;
use slint::Global;

use super::AudioPage;
use crate::rows::Rows;
use crate::ui::{Calibration, CalibrationPhase, CalibrationRow};
use crate::window;
use crate::worker::{Worker, noted};

pub struct Panel {
    // A calibration takes fifteen seconds: the other answers of the page do not wait for it.
    pub(super) worker: Worker,
    pub(super) assistant: RefCell<Assistant>,
    rows: Rows<CalibrationRow>,
}

impl Panel {
    pub fn new(worker: Worker) -> Self {
        Self {
            worker,
            assistant: RefCell::default(),
            rows: Rows::default(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.assistant.borrow().is_running()
    }
}

impl AudioPage {
    pub(super) fn connect_calibration(self: &Rc<Self>) {
        let shown = Calibration::get(&self.ui);
        shown.set_rows(self.calibration.rows.model());
        let page = Rc::downgrade(self);
        macro_rules! on {
            ($connect:ident, |$page:ident| $action:expr) => {{
                let page = page.clone();
                shown.$connect(move || {
                    if let Some($page) = page.upgrade() {
                        $page.move_the_focus(true);
                        $action;
                    }
                });
            }};
        }
        on!(on_ask, |page| page.turn(Assistant::ask));
        on!(on_give_up, |page| page.turn(Assistant::give_up));
        on!(on_ignore, |page| page.turn(Assistant::close));
        on!(on_start, |page| page.start_calibration());
        on!(on_apply, |page| page.apply_calibration());
    }

    // Each step takes the focus, but not when the page opens on one that was already there.
    pub(super) fn move_the_focus(&self, moves: bool) {
        Calibration::get(&self.ui).set_moves_focus(moves);
    }

    fn turn(&self, step: impl FnOnce(&mut Assistant)) {
        step(&mut self.calibration.assistant.borrow_mut());
        self.refresh();
    }

    fn start_calibration(&self) {
        if !self.calibration.assistant.borrow_mut().start() {
            return;
        }
        self.calibration.worker.run(
            |core| core.calibrate(),
            |answer| window::with_page(|page| page.audio().calibrated(answer)),
        );
        self.refresh();
    }

    pub(super) fn calibrated(&self, answer: Result<calibrate::Calibration, Localized>) {
        let answer = noted(answer, "calibrage");
        self.turn(|assistant| assistant.finished(answer));
    }

    // Saved at once: the panel already said that the replay restarts.
    fn apply_calibration(&self) {
        let assistant = self.calibration.assistant.borrow();
        let Some(result) = assistant.result() else {
            return;
        };
        let mut config = self.draft.config();
        config.audio = with_proposals(&config.audio, result);
        drop(assistant);
        self.calibration.assistant.borrow_mut().close();
        self.draft.commit(&config);
        self.refresh();
    }

    pub(super) fn draw_calibration(&self, config: &EngineConfig) {
        let assistant = self.calibration.assistant.borrow();
        let language = self.core.language();
        let shown = Calibration::get(&self.ui);
        let armed = self.draft.armed();
        let said = |key: &str| text(language, key);
        let mut warning = said("settings.calibration.warning");
        if armed {
            warning = format!("{warning} {}", said("settings.calibration.warningArmed"));
        }
        let results = assistant.result();
        let results = results.map(|result| result_rows(language, result, &config.audio));
        let results = results.unwrap_or_default();
        let error = assistant.error().map(|error| render(language, error));
        let restart = self.draft.restart_key().map(said);
        shown.set_button(said(assistant.button_key()).into());
        shown.set_blocked(self.draft.pending().is_some());
        shown.set_error(error.unwrap_or_default().into());
        shown.set_warning(warning.into());
        shown.set_with_microphone(config.audio.record_microphone);
        shown.set_has_proposal(results.iter().any(|row| row.proposed.is_some()));
        shown.set_restart(restart.unwrap_or_default().into());
        let rows = results.into_iter().map(|row| CalibrationRow {
            title: row.title.into(),
            measured: row.measured.into(),
            proposed: proposed_text(language, row.proposed).into(),
        });
        self.calibration.rows.replace(rows.collect());
        shown.set_phase(match assistant.phase() {
            Phase::Idle => CalibrationPhase::Idle,
            Phase::Confirm => CalibrationPhase::Confirm,
            Phase::Running => CalibrationPhase::Running,
            Phase::Done => CalibrationPhase::Done,
        });
    }
}

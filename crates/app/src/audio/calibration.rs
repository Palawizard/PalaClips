use std::cell::{Cell, RefCell};
use std::rc::Rc;

use palaclips_app_core::AppCore;
use palaclips_app_core::i18n::text;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::calibration::{
    Assistant, Phase, is_a_virtual_chain, proposed_text, result_label, result_rows, warning_text,
    with_proposals,
};
use palaclips_engine::EngineConfig;
use palaclips_engine::calibrate::Calibration;
use palaclips_engine::events::Localized;
use slint::Global;

use super::AudioPage;
use crate::rows::Rows;
use crate::ui::{self, CalibrationPhase, CalibrationRow, MainWindow};
use crate::wiring::on;
use crate::worker::{Worker, noted};

pub struct Panel {
    // A calibration takes fifteen seconds: the other answers of the page do not wait for it.
    pub(super) worker: Worker,
    pub(super) assistant: RefCell<Assistant>,
    applying: Cell<Option<u64>>,
    rows: Rows<CalibrationRow>,
}

impl Panel {
    pub fn new(worker: Worker) -> Self {
        Self {
            worker,
            assistant: RefCell::default(),
            applying: Cell::default(),
            rows: Rows::default(),
        }
    }

    // Without the list, the advice is given to everyone.
    pub(super) fn programs_listed(
        &self,
        ui: &MainWindow,
        programs: Result<Vec<String>, Localized>,
    ) {
        let runs = programs.map_or(true, |programs| {
            programs.iter().any(|exe| is_a_virtual_chain(exe))
        });
        ui::Calibration::get(ui).set_with_virtual_chain(runs);
    }

    // Once the window is open: the end of a measure that still runs then comes to it.
    pub(super) fn resume(&self, core: &AppCore) {
        let runs = core.is_calibrating();
        let last = core.last_calibration();
        self.assistant.borrow_mut().resume(runs, last);
    }
}

impl AudioPage {
    pub(super) fn connect_calibration(self: &Rc<Self>) {
        let shown = ui::Calibration::get(&self.ui);
        shown.set_rows(self.calibration.rows.model());
        let page = Rc::downgrade(self);
        on!(shown, page, on_ask, |page| page
            .step(|page| page.turn(Assistant::ask)));
        on!(shown, page, on_give_up, |page| page
            .step(|page| page.turn(Assistant::give_up)));
        on!(shown, page, on_ignore, |page| page
            .step(|page| page.close_calibration()));
        on!(shown, page, on_start, |page| page
            .step(|page| page.start_calibration()));
        on!(shown, page, on_apply, |page| page
            .step(|page| page.apply_calibration()));
    }

    // Each step takes the focus, but not when the page opens on one that was already there.
    pub(super) fn move_the_focus(&self, moves: bool) {
        ui::Calibration::get(&self.ui).set_moves_focus(moves);
    }

    fn step(&self, action: impl FnOnce(&Self)) {
        self.move_the_focus(true);
        action(self);
    }

    fn turn(&self, step: impl FnOnce(&mut Assistant)) {
        step(&mut self.calibration.assistant.borrow_mut());
        self.refresh();
    }

    fn change_waits(&self) -> bool {
        self.draft.pending().is_some()
    }

    fn start_calibration(&self) {
        let mut assistant = self.calibration.assistant.borrow_mut();
        if !assistant.can_start(self.change_waits()) {
            return;
        }
        assistant.start();
        drop(assistant);
        self.calibration.worker.act(
            Vec::new(),
            |core| noted(core.calibrate(), "calibrage"),
            |page, answer| page.calibrated(answer),
        );
        self.refresh();
    }

    pub fn calibrated(&self, answer: Result<Calibration, Localized>) {
        self.turn(|assistant| assistant.finished(answer));
    }

    fn close_calibration(&self) {
        self.core.forget_calibration();
        self.turn(Assistant::close);
    }

    // Saved at once: the panel already said that the replay restarts.
    fn apply_calibration(&self) {
        let assistant = self.calibration.assistant.borrow();
        let Some(result) = assistant.result() else {
            return;
        };
        let mut config = self.draft.config();
        let rows = result_rows(self.core.language(), result, &config.audio);
        if !assistant.can_apply(self.change_waits(), &rows) {
            return;
        }
        config.audio = with_proposals(&config.audio, result);
        drop(assistant);
        // Forgotten with the save: the window may be closed when its answer comes.
        let save = self.draft.commit(&config, AppCore::forget_calibration);
        self.calibration.applying.set(save);
        self.refresh();
    }

    // Refused, the proposals stay on the page to be applied again.
    pub fn saved(&self, number: u64, well: bool) {
        if self.calibration.applying.get() != Some(number) {
            return;
        }
        self.calibration.applying.set(None);
        if well {
            self.close_calibration();
        }
    }

    pub(super) fn draw_calibration(&self, config: &EngineConfig) {
        let assistant = self.calibration.assistant.borrow();
        let language = self.core.language();
        let shown = ui::Calibration::get(&self.ui);
        let said = |key: &str| text(language, key);
        let results = assistant.result();
        let results = results.map(|result| result_rows(language, result, &config.audio));
        let results = results.unwrap_or_default();
        let error = assistant.error().map(|error| message(language, error));
        let restart = self.draft.restart_key().map(said);
        shown.set_button(said(assistant.button_key()).into());
        let change_waits = self.change_waits();
        shown.set_can_ask(assistant.can_ask(change_waits));
        shown.set_can_start(assistant.can_start(change_waits));
        shown.set_can_apply(assistant.can_apply(change_waits, &results));
        shown.set_error(error.unwrap_or_default().into());
        shown.set_warning(warning_text(language, self.draft.armed()).into());
        shown.set_with_microphone(config.audio.record_microphone);
        shown.set_restart(restart.unwrap_or_default().into());
        let rows = results.into_iter().map(|row| CalibrationRow {
            label: result_label(language, &row).into(),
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

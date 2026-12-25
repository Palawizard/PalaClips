use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use palaclips_app_core::AppCore;
use palaclips_app_core::checks::check_buffer_folder;
use palaclips_app_core::system::memory_status;
use palaclips_app_core::view::destination::Section;
use palaclips_app_core::view::quality_tabs::{QualityTab, TabKey, changed_tabs};
use palaclips_app_core::view::settings::quality::encoders::Encoders;
use palaclips_app_core::view::settings::quality::questions::{Answer, Look, Question};
use palaclips_app_core::view::settings::quality::sizes::{Line, Style};
use palaclips_app_core::view::settings::quality::{Facts, Scope, follow_the_replay, source_height};
use palaclips_engine::EngineConfig;
use palaclips_engine::config::{ReplaySettings, ReplayStorage};
use palaclips_engine::encode::EncoderInfo;
use palaclips_engine::events::Localized;
use slint::{ComponentHandle, Global, Model, ModelRc};

use crate::draft::{Owner, PageDraft};
use crate::estimates::{Estimates, Measured, measure};
use crate::menus::Choices;
use crate::rows::Rows;
use crate::ui::{
    Amount, EstimateLine, EstimatePart, EstimateStyle, MainWindow, QualityQuestion,
    QualitySettings, QualityTabRow, TabStep,
};
use crate::wiring::on;
use crate::worker::{Worker, noted};
use crate::{dialogs, window};

const OWNER: Owner = Owner::Settings(Section::Replay);

#[derive(Default)]
struct State {
    estimates: Estimates,
    encoders: Encoders,
    free_memory: Option<u64>,
    // Until the folder picked has been tried.
    picking: bool,
}

// The answers keep their list from one drawing to the next, and with it the focus of the buttons.
#[derive(Default)]
struct Asked {
    name: String,
    choices: Choices<Answer>,
    typed: Option<fn(u32) -> Answer>,
}

#[derive(Default)]
struct Models {
    tabs: Rows<QualityTabRow>,
    lines: Rows<EstimateLine>,
    questions: Rows<QualityQuestion>,
}

pub struct QualitySection {
    ui: MainWindow,
    core: Arc<AppCore>,
    worker: Rc<Worker>,
    draft: Rc<PageDraft>,
    tab: Cell<QualityTab>,
    state: RefCell<State>,
    asked: RefCell<Vec<Asked>>,
    models: Models,
}

impl QualitySection {
    pub fn new(
        ui: &MainWindow,
        core: &Arc<AppCore>,
        worker: &Rc<Worker>,
        draft: &Rc<PageDraft>,
    ) -> Rc<Self> {
        let section = Rc::new(Self {
            ui: ui.clone_strong(),
            core: core.clone(),
            worker: worker.clone(),
            draft: draft.clone(),
            tab: Cell::default(),
            state: RefCell::default(),
            asked: RefCell::default(),
            models: Models::default(),
        });
        section.connect();
        section
    }

    fn connect(self: &Rc<Self>) {
        let shown = QualitySettings::get(&self.ui);
        shown.set_tabs(self.models.tabs.model());
        shown.set_lines(self.models.lines.model());
        shown.set_questions(self.models.questions.model());
        let section = Rc::downgrade(self);
        on!(shown, section, on_choose_tab, |section, index| {
            section.choose(QualityTab::ALL[index as usize]);
        });
        on!(shown, section, on_step_tab, |section, step| {
            section.choose(section.tab.get().after(key_of(step)));
        });
        on!(shown, section, on_follow, |section, follows| section
            .draft
            .edit(|config| follow_the_replay(config, follows)));
        on!(shown, section, on_to_disk, |section| section
            .answer(Answer::Storage(ReplayStorage::Disk)));
        on!(shown, section, on_change_folder, |section| section
            .change_folder());
        on!(shown, section, on_answer, |section, question, choice| {
            let answer = section.asked(question, |asked| asked.choices.at(choice));
            if let Some(answer) = answer {
                section.answer(answer);
            }
        });
        on!(
            shown,
            section,
            on_set_amount,
            |section, question, amount| {
                let answer = section.asked(question, |asked| asked.typed);
                if let Some(answer) = answer {
                    section.answer(answer(amount as u32));
                }
            }
        );
    }

    // A link to a part of the page shows where it leads.
    pub fn aim(&self, wanted: Option<QualityTab>) {
        if let Some(tab) = wanted {
            self.tab.set(tab);
        }
        QualitySettings::get(&self.ui).set_arrived(wanted.is_some());
    }

    // The screen, the graphics card and the memory may have changed in the meantime.
    pub fn open(&self) {
        let memory = noted(memory_status(), OWNER.id());
        {
            let mut state = self.state.borrow_mut();
            state.estimates.forget();
            state.encoders.forget_what_was_lowered();
            state.free_memory = memory.ok().map(|memory| memory.available_bytes);
        }
        self.estimate(&self.draft.config());
        self.worker.run(
            |core| noted(core.encoders(), OWNER.id()),
            |encoders| {
                window::with_page(|page| page.settings().quality().encoders_read(encoders));
            },
        );
    }

    pub fn encoders_read(&self, encoders: Result<Vec<EncoderInfo>, Localized>) {
        self.state.borrow_mut().encoders.answered(encoders);
        window::with_page(|page| page.settings().refresh());
    }

    pub fn source_changed(&self) {
        self.state.borrow_mut().estimates.forget();
    }

    fn estimate(&self, config: &EngineConfig) {
        if self.state.borrow_mut().estimates.ask(config) {
            let config = config.clone();
            self.worker.run(
                move |_| measure(&config),
                |measured| {
                    window::with_page(|page| page.settings().quality().estimated(measured));
                },
            );
        }
    }

    pub fn estimated(&self, measured: Measured) {
        self.state.borrow_mut().estimates.answered(measured);
        window::with_page(|page| page.settings().refresh());
    }

    fn choose(&self, tab: QualityTab) {
        self.tab.set(tab);
        self.draw();
    }

    fn asked<T>(&self, question: i32, read: impl FnOnce(&Asked) -> Option<T>) -> Option<T> {
        let asked = self.asked.borrow();
        asked.get(usize::try_from(question).ok()?).and_then(read)
    }

    fn answer(&self, answer: Answer) {
        let mut config = self.draft.config();
        {
            let mut state = self.state.borrow_mut();
            let source = source_height(state.estimates.replay.as_ref());
            let scope = Scope::of(self.tab.get());
            answer.apply(&mut config, &mut state.encoders, scope, source);
        }
        self.draft.change(&config);
    }

    fn change_folder(self: &Rc<Self>) {
        if std::mem::replace(&mut self.state.borrow_mut().picking, true) {
            return;
        }
        self.draft.forget_the_messages();
        let folder = self.draft.config().replay.disk_folder().ok();
        let section = Rc::downgrade(self);
        let asked = dialogs::pick_folder(
            self.ui.window(),
            self.core.language(),
            "dialog.bufferDir",
            folder.as_deref().and_then(Path::parent),
            move |folder| {
                if let Some(section) = section.upgrade() {
                    section.folder_picked(folder);
                }
            },
        );
        if let Err(error) = asked {
            self.state.borrow_mut().picking = false;
            window::with_page(|page| page.fail_from(OWNER, error));
        }
        window::with_page(|page| page.settings().refresh());
    }

    fn folder_picked(&self, folder: Option<PathBuf>) {
        let Some(folder) = folder else {
            self.state.borrow_mut().picking = false;
            return;
        };
        self.worker.act(
            Vec::new(),
            move |_| {
                let replay = ReplaySettings {
                    disk_dir: Some(folder.clone()),
                    ..ReplaySettings::default()
                };
                noted(check_buffer_folder(&replay).map(|()| folder), OWNER.id())
            },
            |page, answer| {
                let section = page.settings().quality();
                section.state.borrow_mut().picking = false;
                match answer {
                    Ok(folder) => section
                        .draft
                        .edit(|config| config.replay.disk_dir = Some(folder)),
                    Err(error) => page.fail_from(OWNER, error),
                }
            },
        );
    }

    pub fn draw(&self) {
        let config = self.draft.config();
        self.estimate(&config);
        let tab = self.tab.get();
        self.draw_the_tabs(tab, &config);
        let state = self.state.borrow();
        let facts = Facts {
            language: self.core.language(),
            config: &config,
            replay: state.estimates.replay.as_ref(),
            recording: state.estimates.of_the_recordings(),
            encoders: &state.encoders,
            free_memory: state.free_memory,
        };
        let lines = facts.lines(tab).iter().map(line_row).collect();
        self.models.lines.update(lines, |_| (), same_line);
        let shown = QualitySettings::get(&self.ui);
        let alert = facts.ram_alert().filter(|_| tab == QualityTab::Replay);
        shown.set_ram_alert(alert.unwrap_or_default().into());
        shown.set_asks_to_follow(tab == QualityTab::Recording);
        shown.set_follows(config.record.video.is_none());
        self.draw_the_questions(facts.questions(tab));
    }

    fn draw_the_tabs(&self, chosen: QualityTab, config: &EngineConfig) {
        let language = self.core.language();
        let changed = changed_tabs(&self.draft.saved(), config);
        let row = |tab: QualityTab| {
            let waits = changed.contains(&tab);
            QualityTabRow {
                text: tab.name(language).into(),
                label: tab.label(language, waits).into(),
                waits,
            }
        };
        self.models.tabs.replace(QualityTab::ALL.map(row).into());
        QualitySettings::get(&self.ui).set_tab(chosen as i32);
    }

    fn draw_the_questions(&self, questions: Vec<Question>) {
        let mut asked = self.asked.borrow_mut();
        let names = questions.iter().map(|question| &question.name);
        if !asked.iter().map(|asked| &asked.name).eq(names) {
            let fresh = |question: &Question| Asked {
                name: question.name.clone(),
                ..Asked::default()
            };
            *asked = questions.iter().map(fresh).collect();
        }
        let rows = questions.into_iter().zip(asked.iter_mut());
        let rows = rows.map(|(question, asked)| asked.row(question)).collect();
        self.models
            .questions
            .update(rows, |row| row.name.clone(), QualityQuestion::eq);
    }
}

impl Asked {
    fn row(&mut self, question: Question) -> QualityQuestion {
        self.choices.offer(question.offers);
        self.typed = question.amount.as_ref().map(|amount| amount.answer);
        let amount = question.amount.map(|amount| Amount {
            label: amount.label.into(),
            unit: amount.unit.into(),
            value: amount.value as i32,
            least: *amount.range.start() as i32,
            most: *amount.range.end() as i32,
        });
        QualityQuestion {
            label: question.label.into(),
            name: question.name.into(),
            help: question.help.text.into(),
            warns: question.help.warns,
            side_by_side: question.look == Look::SideBySide,
            choices: self.choices.model(),
            current: self.choices.place(&question.chosen),
            has_amount: amount.is_some(),
            amount: amount.unwrap_or_default(),
            folder: question.folder.unwrap_or_default().into(),
        }
    }
}

fn key_of(step: TabStep) -> TabKey {
    match step {
        TabStep::Left => TabKey::Left,
        TabStep::Right => TabKey::Right,
        TabStep::Home => TabKey::Home,
        TabStep::End => TabKey::End,
    }
}

fn style_of(style: Style) -> EstimateStyle {
    match style {
        Style::Prose => EstimateStyle::Prose,
        Style::Detail => EstimateStyle::Detail,
        Style::Figure => EstimateStyle::Figure,
        Style::Title => EstimateStyle::Title,
        Style::Headline => EstimateStyle::Headline,
    }
}

fn line_row(line: &Line) -> EstimateLine {
    let part = |part: &palaclips_app_core::view::settings::quality::sizes::Part| EstimatePart {
        text: part.text.as_str().into(),
        style: style_of(part.style),
    };
    let parts: Vec<EstimatePart> = line.0.iter().map(part).collect();
    EstimateLine {
        said: line.said().into(),
        tallest: style_of(line.tallest()),
        parts: ModelRc::from(parts.as_slice()),
    }
}

// Two lists are the same for Slint only when they are the same object.
fn same_line(shown: &EstimateLine, wanted: &EstimateLine) -> bool {
    shown.parts.iter().eq(wanted.parts.iter())
}

use palaclips_app_core::i18n::text;
use palaclips_app_core::testing::TestApp;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::VideoCodec;
use palaclips_engine::encode::Size;
use palaclips_engine::engine::estimate_replay_of;
use palaclips_engine::events::EngineState;
use slint::platform::Key;
use slint::private_unstable_api::re_exports::AccessibleRole;

use super::*;
use crate::testing::{LostStates, Opened, label, read_in, state_changed};
use crate::ui::{AnswerRow, Footer, OnboardingStep, Place, Shell};

mod journey;
mod questions;
mod trial;

const BUTTON: AccessibleRole = AccessibleRole::Button;

fn device(id: &str, name: &str) -> AudioDevice {
    AudioDevice {
        id: id.into(),
        name: name.into(),
        default: id == "front",
    }
}

fn computer(supported: bool) -> FirstLaunchChecks {
    FirstLaunchChecks {
        windows_build: Some(if supported { 26_100 } else { 19_045 }),
        windows_supported: supported,
        clips_dir_problem: None,
    }
}

fn encoder(hardware: bool, works: bool) -> EncoderInfo {
    EncoderInfo {
        adapter: None,
        name: if hardware { "h264_nvenc" } else { "h264_mf" }.into(),
        description: String::new(),
        codec: VideoCodec::H264,
        hardware,
        failure: (!works).then(|| "refused".into()),
    }
}

fn screen(device: &str, primary: bool) -> TargetInfo {
    TargetInfo::Monitor {
        device_name: device.into(),
        monitor_path: None,
        name: format!("Écran {device}"),
        width: 2560,
        height: 1440,
        refresh_rate: 240,
        primary,
    }
}

impl Opened {
    fn wizard(&self) -> Onboarding<'_> {
        Onboarding::get(self.page.ui())
    }

    fn step_asked(&self) -> OnboardingStep {
        self.wizard().get_step()
    }

    fn title(&self) -> String {
        self.wizard().get_title().into()
    }

    fn said(&self, app: &TestApp, key: &str) -> String {
        text(app.core.language(), key)
    }

    fn shows(&self, start: &str) -> bool {
        let mut shown = read_in(self.window()).into_iter();
        shown.any(|item| label(&item).starts_with(start))
    }

    // As if the computer had answered: a test never looks for the encoders of its machine.
    fn computer_says(&self, encoders: Result<Vec<EncoderInfo>, Localized>, inputs: &[&str]) {
        let names = inputs.iter().enumerate();
        let inputs = names.map(|(index, name)| device(["front", "desk"][index], name));
        self.computer_hears(encoders, Ok(inputs.collect()));
    }

    fn computer_hears(
        &self,
        encoders: Result<Vec<EncoderInfo>, Localized>,
        inputs: Result<Vec<AudioDevice>, Localized>,
    ) {
        self.plug(inputs.clone());
        let page = self.page.onboarding();
        page.read(Ok(computer(true)), encoders, inputs);
        self.work_done();
    }

    fn plug(&self, inputs: Result<Vec<AudioDevice>, Localized>) {
        let plug = move |_: &AppCore| {
            crate::audio::system::plug(inputs);
            Some(())
        };
        self.page.worker().run(plug, |_| {});
        self.work_done();
    }

    // Of a screen that is not the one of the machine.
    fn measured_on_a_large_screen(&self) {
        let page = self.page.onboarding();
        let measured = estimate_replay_of(&page.draft().config(), Size::new(2560, 1440));
        page.estimated((Some(measured), None));
    }

    fn on_screens(app: &TestApp) -> Self {
        let opened = Self::first_launch(app);
        opened.computer_says(Ok(vec![encoder(true, true)]), &["Micro façade"]);
        opened
    }

    fn forward(&self) {
        self.wizard().invoke_go_forward();
        self.work_done();
    }

    fn back(&self) {
        self.wizard().invoke_go_back();
        self.work_done();
    }

    // The lit card is over, then the next question is there.
    fn answered(&self) {
        self.work_done();
        self.screen.after(PICKED.as_millis() as u64 + 1);
        self.work_done();
    }

    fn at_question(app: &TestApp, question: Question) -> Self {
        let opened = Self::on_screens(app);
        opened.ask_again(question);
        opened
    }

    fn ask_again(&self, question: Question) {
        let page = self.page.onboarding();
        page.state.borrow_mut().journey.edit(question);
        page.arrive();
        self.work_done();
    }

    fn footer_error(&self) -> String {
        Footer::get(self.page.ui()).get_error().into()
    }
}

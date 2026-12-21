use std::collections::HashMap;

use palaclips_app_core::i18n::Language;
use palaclips_app_core::view::audio::candidates::{Heard, Open};
use palaclips_app_core::view::audio::{
    DeviceChoice, chosen, desktop_choice, desktop_choices, device_choices,
};
use palaclips_engine::EngineConfig;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::sources::{AppSession, AudioDevice};

use super::apps::Refusal;

// What makes the list of the other applications different, beside their levels.
type Signature = (Vec<(String, u32, bool)>, bool);

#[derive(Default)]
pub struct State {
    pub outputs: Option<Vec<AudioDevice>>,
    pub inputs: Option<Vec<AudioDevice>>,
    pub sessions: Option<Vec<AppSession>>,
    pub windows: Option<Vec<TargetInfo>>,
    pub heard: Heard,
    signature: Signature,
    // By exe name, in the order of the list.
    pub candidates: Vec<String>,
    pub held: Option<String>,
    pub refused_names: HashMap<String, String>,
    pub refusal: Option<Refusal>,
}

impl State {
    pub fn open<'a>(&'a self, config: &'a EngineConfig) -> Open<'a> {
        Open {
            sessions: self.sessions.as_deref().unwrap_or_default(),
            windows: self.windows.as_deref().unwrap_or_default(),
            game_names: &config.storage.game_names,
        }
    }

    // A list whose focused application went away is free to move again.
    pub fn has_the_focus_in_the_list(&self) -> bool {
        let held = self.held.as_ref();
        held.is_some_and(|exe| self.candidates.contains(exe))
    }

    pub fn level_of(&self, exe: &str) -> f32 {
        let mut sessions = self.sessions.iter().flatten();
        let session = sessions.find(|session| session.exe_name.eq_ignore_ascii_case(exe));
        session.map_or(0.0, |session| session.peak)
    }

    // True when the list has to be drawn again, not only its levels.
    pub fn hear(&mut self, sessions: Vec<AppSession>, now_ms: u64) -> bool {
        self.heard.listen(&sessions, now_ms);
        let signature = (self.heard.signature(&sessions, now_ms), self.held.is_some());
        let first = self.sessions.replace(sessions).is_none();
        let changed = first || self.signature != signature;
        self.signature = signature;
        changed
    }

    // The choices and the index of the current one.
    pub fn outputs(&self, language: Language, audio: &AudioSettings) -> (Vec<DeviceChoice>, usize) {
        let Some(devices) = &self.outputs else {
            return Default::default();
        };
        let mut choices = desktop_choices(language, devices);
        let index = chosen(language, &mut choices, desktop_choice(audio));
        (choices, index)
    }

    pub fn inputs(&self, language: Language, audio: &AudioSettings) -> (Vec<DeviceChoice>, usize) {
        let Some(devices) = &self.inputs else {
            return Default::default();
        };
        let mut choices = device_choices(language, devices);
        let id = audio.microphone_device_id.as_deref().unwrap_or_default();
        let index = chosen(language, &mut choices, id);
        (choices, index)
    }
}

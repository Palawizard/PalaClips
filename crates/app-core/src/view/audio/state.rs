use std::collections::HashMap;

use palaclips_engine::EngineConfig;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::Localized;
use palaclips_engine::sources::{AppSession, AudioDevice};

use super::candidates::{Heard, Open};
use super::{DeviceChoice, chosen, desktop_choice, desktop_choices, device_choices};
use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::games::same_exe;
use crate::view::listed::Listed;

// Why the application picked from its file did not get a track.
#[derive(Debug)]
pub enum Refusal {
    AlreadyTracked(String),
    Unreadable(Localized),
}

impl Refusal {
    fn text(&self, language: Language) -> String {
        match self {
            Self::AlreadyTracked(name) => phrase(
                language,
                "settings.audio.alreadyTracked",
                &[("name", name.as_str().into())],
            ),
            Self::Unreadable(error) => message(language, error),
        }
    }
}

// What makes the list of the other applications different, beside their levels.
#[derive(Debug, PartialEq)]
struct Signature {
    applications: Vec<(String, u32, bool)>,
    held: bool,
    failed: bool,
}

// What the audio page knows of the computer, and what it refused last.
#[derive(Debug, Default)]
pub struct AudioState {
    pub outputs: Listed<AudioDevice>,
    pub inputs: Listed<AudioDevice>,
    pub sessions: Listed<AppSession>,
    pub windows: Listed<TargetInfo>,
    pub heard: Heard,
    signature: Option<Signature>,
    // By exe name, in the order of the list.
    pub candidates: Vec<String>,
    pub held: Option<String>,
    pub refused_names: HashMap<String, String>,
    pub refusal: Option<Refusal>,
}

impl AudioState {
    pub fn open<'a>(&'a self, config: &'a EngineConfig) -> Open<'a> {
        Open {
            sessions: self.sessions.items(),
            windows: self.windows.items(),
            game_names: &config.storage.game_names,
        }
    }

    // Before that, an application that is not found may still be open.
    pub fn knows_the_apps(&self) -> bool {
        self.sessions.is_known() && self.windows.is_known()
    }

    pub fn apps_error(&self, language: Language) -> String {
        let error = self.sessions.error().or(self.windows.error());
        error.map_or_else(String::new, |error| message(language, error))
    }

    pub fn devices_error(&self, language: Language) -> String {
        let error = self.outputs.error().or(self.inputs.error());
        error.map_or_else(String::new, |error| message(language, error))
    }

    pub fn refusal_text(&self, language: Language) -> String {
        let refusal = self.refusal.as_ref();
        refusal.map_or_else(String::new, |refusal| refusal.text(language))
    }

    // They answered a list of tracks that is no longer the one shown.
    pub fn forget_the_refusals(&mut self) {
        self.refused_names.clear();
        self.refusal = None;
    }

    // Why the list of the other applications is empty, once it is known.
    pub fn nothing_text(&self, language: Language, search: &str) -> String {
        if !self.knows_the_apps() || !self.candidates.is_empty() {
            return String::new();
        }
        let key = if search.trim().is_empty() {
            "settings.audio.noOther"
        } else {
            "settings.audio.noMatch"
        };
        text(language, key)
    }

    // A list whose focused application went away is free to move again.
    pub fn has_the_focus_in_the_list(&self) -> bool {
        let held = self.held.as_ref();
        held.is_some_and(|exe| self.candidates.contains(exe))
    }

    pub fn level_of(&self, exe: &str) -> f32 {
        if self.sessions.error().is_some() {
            return 0.0;
        }
        let mut sessions = self.sessions.items().iter();
        let session = sessions.find(|session| same_exe(&session.exe_name, exe));
        session.map_or(0.0, |session| session.peak)
    }

    // True when the list has to be drawn again, not only its levels.
    pub fn hear(&mut self, answer: Result<Vec<AppSession>, Localized>, now_ms: u64) -> bool {
        if let Ok(sessions) = &answer {
            self.heard.listen(sessions, now_ms);
        }
        self.sessions.answered(answer);
        let signature = Some(Signature {
            applications: self.heard.signature(self.sessions.items(), now_ms),
            held: self.held.is_some(),
            failed: self.sessions.error().is_some(),
        });
        let changed = self.signature != signature;
        self.signature = signature;
        changed
    }

    // The choices and the index of the current one.
    pub fn outputs(&self, language: Language, audio: &AudioSettings) -> (Vec<DeviceChoice>, usize) {
        if !self.outputs.is_known() {
            return Default::default();
        }
        let mut choices = desktop_choices(language, self.outputs.items());
        let index = chosen(language, &mut choices, desktop_choice(audio));
        (choices, index)
    }

    pub fn inputs(&self, language: Language, audio: &AudioSettings) -> (Vec<DeviceChoice>, usize) {
        if !self.inputs.is_known() {
            return Default::default();
        }
        let mut choices = device_choices(language, self.inputs.items());
        let id = audio.microphone_device_id.as_deref().unwrap_or_default();
        let index = chosen(language, &mut choices, id);
        (choices, index)
    }
}

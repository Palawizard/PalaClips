use std::collections::HashMap;

use palaclips_engine::EngineConfig;
use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::Localized;
use palaclips_engine::sources::{AppSession, AudioDevice};

use super::candidates::{Heard, Open};
use super::texts::name_taken;
use super::{
    DeviceChoice, NameChoice, Row, chosen, desktop_choice, desktop_choices, device_choices,
    name_choice,
};
use crate::i18n::{Language, text};
use crate::view::alerts::message;
use crate::view::games::same_exe;
use crate::view::last_list::LastList;

// A refusal that stayed on screen for less than that was not read.
const READING_MS: u64 = 3_000;

#[derive(Debug, PartialEq)]
struct Signature {
    applications: Vec<(String, u32, bool)>,
    held: bool,
    failed: bool,
}

#[derive(Debug, Default)]
pub struct AudioState {
    pub outputs: LastList<AudioDevice>,
    pub inputs: LastList<AudioDevice>,
    pub sessions: LastList<AppSession>,
    pub windows: LastList<TargetInfo>,
    pub heard: Heard,
    signature: Option<Signature>,
    pub candidates: Vec<String>,
    pub held: Option<String>,
    pub refused_names: HashMap<String, String>,
    last_refused: Option<(String, u64)>,
    pub refusal: Option<Localized>,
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
        refusal.map_or_else(String::new, |refusal| message(language, refusal))
    }

    pub fn refuse_name(&mut self, key: &str, name: String, now_ms: u64) {
        self.refused_names.insert(key.to_owned(), name);
        self.last_refused = Some((key.to_owned(), now_ms));
    }

    // Leaving the page takes the focus from a field: its refusal comes too late to be read there.
    pub fn take_unread_refusal(&mut self, now_ms: u64) -> Option<Localized> {
        let (key, since_ms) = self.last_refused.take()?;
        let name = self.refused_names.get(&key)?;
        (now_ms.saturating_sub(since_ms) < READING_MS).then(|| name_taken(name))
    }

    // The track that had the name was removed or renamed: refusing it is no longer true.
    pub fn forget_the_free_names(&mut self, rows: &[Row]) {
        self.refused_names
            .retain(|key, name| matches!(name_choice(rows, key, name), NameChoice::Taken(_)));
    }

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

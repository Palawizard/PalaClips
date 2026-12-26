use std::collections::HashSet;

use palaclips_engine::EngineConfig;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::Localized;
use palaclips_engine::sources::{AppSession, AudioDevice};

use super::candidates::{Heard, Open};
use super::texts::name_taken;
use super::{
    NameChoice, Row, desktop_choice, desktop_choices, microphone_offers, name_choice,
    with_the_chosen,
};
use crate::i18n::Language;
use crate::view::alerts::message;
use crate::view::apps::OpenApps;
use crate::view::choices::Offer;
use crate::view::games::same_exe;
use crate::view::last_list::LastList;
use crate::view::refusals::Refusals;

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
    pub apps: OpenApps,
    pub heard: Heard,
    signature: Option<Signature>,
    pub candidates: Vec<String>,
    pub held: Option<String>,
    pub refused_names: Refusals<String>,
    pub refusal: Option<Localized>,
    // The list of the applications then answers for the game track.
    pub choosing_game: bool,
    // The tracks whose offset and gain are shown.
    unfolded: HashSet<String>,
}

impl AudioState {
    pub fn open<'a>(&'a self, config: &'a EngineConfig) -> Open<'a> {
        Open {
            sessions: self.apps.sessions.items(),
            windows: self.apps.windows.items(),
            game_names: &config.storage.game_names,
        }
    }

    pub fn is_unfolded(&self, key: &str) -> bool {
        self.unfolded.contains(key)
    }

    pub fn unfold_or_fold(&mut self, key: &str) {
        if !self.unfolded.remove(key) {
            self.unfolded.insert(key.to_owned());
        }
    }

    pub fn devices_error(&self, language: Language) -> String {
        let error = self.outputs.error().or(self.inputs.error());
        error.map_or_else(String::new, |error| message(language, error))
    }

    pub fn refusal_text(&self, language: Language) -> String {
        let refusal = self.refusal.as_ref();
        refusal.map_or_else(String::new, |refusal| message(language, refusal))
    }

    pub fn take_unread_refusal(&mut self, now_ms: u64) -> Option<Localized> {
        let name = self.refused_names.take_unread(now_ms)?;
        Some(name_taken(name))
    }

    // The track that had the name was removed or renamed: refusing it is no longer true.
    pub fn forget_the_free_names(&mut self, rows: &[Row]) {
        self.refused_names
            .keep_only(|key, name| matches!(name_choice(rows, key, name), NameChoice::Taken(_)));
    }

    // A list whose focused application went away is free to move again.
    pub fn has_the_focus_in_the_list(&self) -> bool {
        let held = self.held.as_ref();
        held.is_some_and(|exe| self.candidates.contains(exe))
    }

    pub fn level_of(&self, exe: &str) -> f32 {
        if self.apps.sessions.error().is_some() {
            return 0.0;
        }
        let mut sessions = self.apps.sessions.items().iter();
        let session = sessions.find(|session| same_exe(&session.exe_name, exe));
        session.map_or(0.0, |session| session.peak)
    }

    pub fn hear(&mut self, answer: Result<Vec<AppSession>, Localized>, now_ms: u64) -> bool {
        if let Ok(sessions) = &answer {
            self.heard.listen(sessions, now_ms);
        }
        self.apps.sessions.answered(answer);
        let signature = Some(Signature {
            applications: self.heard.signature(self.apps.sessions.items(), now_ms),
            held: self.held.is_some(),
            failed: self.apps.sessions.error().is_some(),
        });
        let changed = self.signature != signature;
        self.signature = signature;
        changed
    }

    pub fn outputs(&self, language: Language, audio: &AudioSettings) -> Vec<Offer<String>> {
        if !self.outputs.is_known() {
            return Default::default();
        }
        let choices = desktop_choices(language, self.outputs.items());
        with_the_chosen(language, choices, desktop_choice(audio))
    }

    pub fn inputs(&self, language: Language, audio: &AudioSettings) -> Vec<Offer<String>> {
        microphone_offers(language, audio, &self.inputs)
    }
}

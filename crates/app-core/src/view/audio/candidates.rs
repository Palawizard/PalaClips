use std::collections::{BTreeMap, HashMap};

use palaclips_engine::capture::TargetInfo;
use palaclips_engine::config::AudioSettings;
use palaclips_engine::sources::AppSession;

use super::is_tracked;

pub const RECENT_SOUND_MS: u64 = 15_000;
pub const SOUND_FLOOR: f32 = 0.003;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub exe: String,
    pub name: String,
    pub process_id: u32,
    // None for an application that has a window but no audio session.
    pub peak: Option<f32>,
}

// When each application was last heard, by exe name in lower case.
#[derive(Debug, Default)]
pub struct Heard(HashMap<String, u64>);

impl Heard {
    pub fn listen(&mut self, sessions: &[AppSession], now_ms: u64) {
        for session in sessions.iter().filter(|session| session.peak > SOUND_FLOOR) {
            self.0.insert(session.exe_name.to_lowercase(), now_ms);
        }
    }

    pub fn recently(&self, exe: &str, now_ms: u64) -> bool {
        let heard = self.0.get(&exe.to_lowercase());
        heard.is_some_and(|at| now_ms.saturating_sub(*at) < RECENT_SOUND_MS)
    }

    // Changes when the list has to be drawn again, not at every level.
    pub fn signature(&self, sessions: &[AppSession], now_ms: u64) -> Vec<(String, u32, bool)> {
        let mut entries: Vec<_> = sessions
            .iter()
            .map(|session| {
                let exe = session.exe_name.to_lowercase();
                let sounding = self.recently(&exe, now_ms);
                (exe, session.process_id, sounding)
            })
            .collect();
        entries.sort();
        entries
    }
}

#[derive(Debug)]
pub struct Open<'a> {
    pub sessions: &'a [AppSession],
    pub windows: &'a [TargetInfo],
    pub game_names: &'a BTreeMap<String, String>,
}

fn all(open: &Open) -> Vec<Candidate> {
    let named = |exe: &str, app: &str| {
        let known = open.game_names.get(&exe.to_lowercase());
        known.map_or_else(|| app.to_owned(), Clone::clone)
    };
    let mut found: Vec<Candidate> = Vec::new();
    for session in open.sessions {
        found.push(Candidate {
            exe: session.exe_name.clone(),
            name: named(&session.exe_name, &session.app_name),
            process_id: session.process_id,
            peak: Some(session.peak),
        });
    }
    for target in open.windows {
        let TargetInfo::Window {
            exe_name,
            app_name,
            process_id,
            ..
        } = target
        else {
            continue;
        };
        let exe = exe_name.to_lowercase();
        if found.iter().all(|known| known.exe.to_lowercase() != exe) {
            found.push(Candidate {
                exe: exe_name.clone(),
                name: named(exe_name, app_name),
                process_id: *process_id,
                peak: None,
            });
        }
    }
    found
}

// By name, the applications heard a moment ago first.
pub fn available(
    open: &Open,
    audio: &AudioSettings,
    query: &str,
    heard: &Heard,
    now_ms: u64,
) -> Vec<Candidate> {
    let needle = query.trim().to_lowercase();
    let matches = |candidate: &Candidate| {
        needle.is_empty()
            || candidate.name.to_lowercase().contains(&needle)
            || candidate.exe.to_lowercase().contains(&needle)
    };
    let mut found = all(open);
    found.retain(|candidate| !is_tracked(audio, &candidate.exe) && matches(candidate));
    found.sort_by_key(|candidate| {
        let quiet = !heard.recently(&candidate.exe, now_ms);
        (
            quiet,
            candidate.name.to_lowercase(),
            candidate.exe.to_lowercase(),
        )
    });
    found
}

// A list that moves under the focus loses the reader: the order shown before is kept.
pub fn in_shown_order(
    fresh: Vec<Candidate>,
    shown: &[String],
    focus_in_list: bool,
) -> Vec<Candidate> {
    if !focus_in_list {
        return fresh;
    }
    let rank = |candidate: &Candidate| {
        let place = shown.iter().position(|exe| *exe == candidate.exe);
        place.unwrap_or(shown.len())
    };
    let mut ordered = fresh;
    ordered.sort_by_key(rank);
    ordered
}

// Which process draws the icon of an application: its audio session when it has one.
pub fn running_processes(open: &Open) -> HashMap<String, u32> {
    all(open)
        .into_iter()
        .map(|candidate| (candidate.exe.to_lowercase(), candidate.process_id))
        .collect()
}

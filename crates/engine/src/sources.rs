use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;
use wasapi::{DeviceEnumerator, Direction, SessionState};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::error::{EngineError, Result};
use crate::readable::readable;

const SNAPSHOT_MAX_AGE: Duration = Duration::from_millis(500);
const SESSION_OWNERS_MAX_AGE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Process {
    pub pid: u32,
    pub parent_pid: u32,
    pub exe_name: String,
    pub created: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioSession {
    pub pid: u32,
    pub exe_name: Option<String>,
    pub display_name: String,
    pub device: String,
    pub active: bool,
    pub peak: f32,
}

pub fn processes() -> Result<Vec<Process>> {
    // SAFETY: the snapshot handle is closed below and the entry size is set before use.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|error| EngineError::Audio(error.message()))?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut list = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let length = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            list.push(Process {
                pid: entry.th32ProcessID,
                parent_pid: entry.th32ParentProcessID,
                exe_name: String::from_utf16_lossy(&entry.szExeFile[..length]),
                created: creation_time(entry.th32ProcessID),
            });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        CloseHandle(snapshot).ok();
        drop_reused_parents(&mut list);
        Ok(list)
    }
}

type Snapshot = Option<(Instant, Arc<Vec<Process>>)>;

pub fn recent_processes() -> Result<Arc<Vec<Process>>> {
    processes_within(SNAPSHOT_MAX_AGE)
}

fn processes_within(max_age: Duration) -> Result<Arc<Vec<Process>>> {
    static LATEST: Mutex<Snapshot> = Mutex::new(None);
    kept_or_read(&mut LATEST.lock(), max_age)
}

fn kept_or_read(latest: &mut Snapshot, max_age: Duration) -> Result<Arc<Vec<Process>>> {
    if let Some((taken, list)) = latest.as_ref()
        && taken.elapsed() < max_age
    {
        return Ok(list.clone());
    }
    let list = Arc::new(processes()?);
    *latest = Some((Instant::now(), list.clone()));
    Ok(list)
}

fn creation_time(pid: u32) -> Option<u64> {
    // SAFETY: the handle only allows querying limited information and is closed before returning.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let result = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
        CloseHandle(process).ok();
        result
            .ok()
            .map(|()| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }
}

fn drop_reused_parents(processes: &mut [Process]) {
    let created: HashMap<u32, Option<u64>> = processes.iter().map(|p| (p.pid, p.created)).collect();
    for process in processes.iter_mut() {
        if let (Some(Some(parent)), Some(child)) =
            (created.get(&process.parent_pid), process.created)
            && *parent > child
        {
            process.parent_pid = 0;
        }
    }
}

pub fn root_pids(processes: &[Process], exe_name: &str) -> Vec<u32> {
    let same_exe: HashSet<u32> = processes
        .iter()
        .filter(|p| p.exe_name.eq_ignore_ascii_case(exe_name))
        .map(|p| p.pid)
        .collect();
    let mut roots: Vec<u32> = processes
        .iter()
        .filter(|p| same_exe.contains(&p.pid) && !same_exe.contains(&p.parent_pid))
        .map(|p| p.pid)
        .collect();
    roots.sort_unstable();
    roots
}

pub fn root_pid(processes: &[Process], exe_name: &str) -> Option<u32> {
    root_pids(processes, exe_name).first().copied()
}

pub fn process_tree(processes: &[Process], root: u32) -> HashSet<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for process in processes.iter().filter(|p| p.pid != p.parent_pid) {
        children
            .entry(process.parent_pid)
            .or_default()
            .push(process.pid);
    }
    let mut tree = HashSet::from([root]);
    let mut pending = vec![root];
    while let Some(pid) = pending.pop() {
        for child in children.get(&pid).into_iter().flatten() {
            if tree.insert(*child) {
                pending.push(*child);
            }
        }
    }
    tree
}

pub fn is_running(exe_name: &str) -> bool {
    match recent_processes() {
        Ok(list) if !list.is_empty() => root_pid(&list, exe_name).is_some(),
        unreadable => {
            tracing::warn!(exe_name, error = ?unreadable.err(), "liste des processus illisible : appli supposée ouverte");
            true
        }
    }
}

pub fn exe_name_of(processes: &[Process], pid: u32) -> Option<&str> {
    processes
        .iter()
        .find(|p| p.pid == pid)
        .map(|p| p.exe_name.as_str())
}

pub fn audio_sessions(processes: &[Process]) -> Result<Vec<AudioSession>> {
    let enumerator = DeviceEnumerator::new().map_err(audio_error)?;
    let mut sessions = Vec::new();
    for device in &enumerator
        .get_device_collection(&Direction::Render)
        .map_err(audio_error)?
    {
        let Some(device) = readable("sortie audio", device) else {
            continue;
        };
        let Some(name) = readable("nom d'une sortie audio", device.get_friendlyname()) else {
            continue;
        };
        let list = device
            .get_iaudiosessionmanager()
            .and_then(|manager| manager.get_audiosessionenumerator())
            .and_then(|list| Ok((list.get_count()?, list)));
        let Some((count, list)) = readable(&format!("sessions de la sortie {name}"), list) else {
            continue;
        };
        for index in 0..count {
            let Ok(control) = list.get_session(index) else {
                continue;
            };
            let Ok(pid) = control.get_process_id() else {
                continue;
            };
            if pid == 0 {
                continue;
            }
            let peak = control
                .get_audiometerinformation()
                .and_then(|meter| meter.get_peak_value())
                .unwrap_or(0.0);
            sessions.push(AudioSession {
                pid,
                exe_name: exe_name_of(processes, pid).map(str::to_owned),
                display_name: control.get_display_name().unwrap_or_default(),
                device: name.clone(),
                active: matches!(control.get_state(), Ok(SessionState::Active)),
                peak,
            });
        }
    }
    Ok(sessions)
}

fn without_owner(sessions: &[AudioSession]) -> HashSet<u32> {
    let unnamed = sessions.iter().filter(|session| session.exe_name.is_none());
    unnamed.map(|session| session.pid).collect()
}

// Reading every process costs more than reading the sessions, and a session can outlive its
// process: an unknown owner is looked for once.
fn name_owners(
    kept: Arc<Vec<Process>>,
    sessions: &mut [AudioSession],
    ownerless: &mut HashSet<u32>,
    read_again: impl FnOnce() -> Result<Arc<Vec<Process>>>,
) -> Result<Arc<Vec<Process>>> {
    if without_owner(sessions).is_subset(ownerless) {
        return Ok(kept);
    }
    let processes = read_again()?;
    for session in sessions.iter_mut() {
        session.exe_name = exe_name_of(&processes, session.pid).map(str::to_owned);
    }
    *ownerless = without_owner(sessions);
    Ok(processes)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub default: bool,
}

pub fn audio_devices(input: bool) -> Result<Vec<AudioDevice>> {
    let _ = wasapi::initialize_mta();
    let direction = if input {
        Direction::Capture
    } else {
        Direction::Render
    };
    let enumerator = DeviceEnumerator::new().map_err(audio_error)?;
    let default = enumerator
        .get_default_device(&direction)
        .ok()
        .and_then(|device| device.get_id().ok());
    let mut devices = Vec::new();
    for device in &enumerator
        .get_device_collection(&direction)
        .map_err(audio_error)?
    {
        let read = device.and_then(|device| Ok((device.get_id()?, device)));
        let Some((id, device)) = readable("périphérique audio", read) else {
            continue;
        };
        let what = format!("nom du périphérique audio {id}");
        let Some(name) = readable(&what, device.get_friendlyname()) else {
            continue;
        };
        devices.push(AudioDevice {
            default: default.as_deref() == Some(id.as_str()),
            id,
            name,
        });
    }
    Ok(devices)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppSession {
    pub exe_name: String,
    pub app_name: String,
    pub process_id: u32,
    pub peak: f32,
}

pub fn app_sessions() -> Result<Vec<AppSession>> {
    static APP_NAMES: parking_lot::Mutex<Option<HashMap<String, String>>> =
        parking_lot::Mutex::new(None);
    static OWNERLESS: Mutex<Option<HashSet<u32>>> = Mutex::new(None);
    let _ = wasapi::initialize_mta();
    let kept = processes_within(SESSION_OWNERS_MAX_AGE)?;
    let mut heard = audio_sessions(&kept)?;
    let processes = name_owners(
        kept,
        &mut heard,
        OWNERLESS.lock().get_or_insert_default(),
        || processes_within(Duration::ZERO),
    )?;
    let own = std::process::id();
    let mut by_exe: HashMap<String, AppSession> = HashMap::new();
    for session in heard {
        let Some(exe_name) = session.exe_name.filter(|_| session.pid != own) else {
            continue;
        };
        let key = exe_name.to_lowercase();
        let entry = by_exe.entry(key.clone()).or_insert_with(|| {
            let process_id = root_pid(&processes, &exe_name).unwrap_or(session.pid);
            let app_name = APP_NAMES
                .lock()
                .get_or_insert_with(HashMap::new)
                .entry(key)
                .or_insert_with(|| {
                    crate::games::exe_path(process_id).map_or_else(
                        || crate::games::clean_exe_stem(&exe_name),
                        |path| crate::games::app_name(&path, &exe_name),
                    )
                })
                .clone();
            AppSession {
                exe_name,
                app_name,
                process_id,
                peak: 0.0,
            }
        });
        entry.peak = entry.peak.max(session.peak);
    }
    let mut sessions: Vec<AppSession> = by_exe.into_values().collect();
    sessions.sort_by(|a, b| a.app_name.cmp(&b.app_name));
    Ok(sessions)
}

pub fn session_peak(roots: &[u32]) -> Result<f32> {
    let loud: Vec<AudioSession> = audio_sessions(&[])?
        .into_iter()
        .filter(|session| session.peak > 0.0 && session.pid != std::process::id())
        .collect();
    if loud.is_empty() {
        return Ok(0.0);
    }
    let processes = processes()?;
    let tree: HashSet<u32> = roots
        .iter()
        .flat_map(|root| process_tree(&processes, *root))
        .collect();
    Ok(loud
        .iter()
        .filter(|session| tree.contains(&session.pid))
        .map(|session| session.peak)
        .fold(0.0, f32::max))
}

fn audio_error(error: wasapi::WasapiError) -> EngineError {
    EngineError::Audio(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, parent_pid: u32, exe_name: &str) -> Process {
        Process {
            pid,
            parent_pid,
            exe_name: exe_name.into(),
            created: Some(u64::from(pid)),
        }
    }

    fn browser_and_friends() -> Vec<Process> {
        vec![
            process(4, 0, "System"),
            process(900, 4, "explorer.exe"),
            process(1200, 900, "chrome.exe"),
            process(1210, 1200, "chrome.exe"),
            process(1220, 1200, "chrome.exe"),
            process(1230, 1220, "audiodg.exe"),
            process(2000, 900, "Update.exe"),
            process(2100, 31337, "Discord.exe"),
            process(2110, 2100, "Discord.exe"),
        ]
    }

    #[test]
    fn root_pid_is_the_process_whose_parent_has_another_exe() {
        let list = browser_and_friends();
        assert_eq!(root_pid(&list, "chrome.exe"), Some(1200));
        assert_eq!(root_pid(&list, "CHROME.EXE"), Some(1200));
        assert_eq!(root_pid(&list, "discord.exe"), Some(2100));
        assert_eq!(root_pid(&list, "vlc.exe"), None);
    }

    #[test]
    fn every_independent_instance_of_an_exe_is_a_root() {
        let list = vec![
            process(900, 4, "explorer.exe"),
            process(12900, 16772, "Vesktop.exe"),
            process(12424, 16772, "Vesktop.exe"),
            process(27692, 12424, "Vesktop.exe"),
            process(32216, 12900, "Vesktop.exe"),
        ];
        assert_eq!(root_pids(&list, "vesktop.exe"), vec![12424, 12900]);
        assert_eq!(root_pids(&list, "vlc.exe"), Vec::<u32>::new());
    }

    #[test]
    fn process_tree_includes_every_descendant() {
        let list = browser_and_friends();
        assert_eq!(
            process_tree(&list, 1200),
            HashSet::from([1200, 1210, 1220, 1230])
        );
        assert_eq!(process_tree(&list, 2110), HashSet::from([2110]));
    }

    #[test]
    fn a_reused_parent_pid_does_not_adopt_an_older_process() {
        let mut list = vec![
            process(17652, 900, "WindowsTerminal.exe"),
            process(22376, 17652, "python.exe"),
            Process {
                created: Some(100),
                ..process(12752, 22376, "zen.exe")
            },
        ];
        drop_reused_parents(&mut list);
        assert_eq!(list[2].parent_pid, 0);
        assert_eq!(list[1].parent_pid, 17652);
        assert_eq!(process_tree(&list, 17652), HashSet::from([17652, 22376]));
    }

    #[test]
    fn unknown_creation_times_keep_the_parent_link() {
        let mut list = vec![
            Process {
                created: None,
                ..process(500, 4, "a.exe")
            },
            process(10, 500, "b.exe"),
        ];
        drop_reused_parents(&mut list);
        assert_eq!(list[1].parent_pid, 500);
    }

    #[test]
    fn an_open_app_is_running_in_any_case() {
        let exe = std::env::current_exe().expect("test binary");
        let exe = exe.file_name().expect("file name").to_string_lossy();
        assert!(is_running(&exe));
        assert!(is_running(&exe.to_uppercase()));
        assert!(!is_running("palaclips-never-started.exe"));
    }

    #[test]
    fn the_kept_process_list_is_read_again_once_too_old() {
        let mut latest = None;
        let first = kept_or_read(&mut latest, Duration::from_secs(3600)).expect("list");
        let kept = kept_or_read(&mut latest, Duration::from_secs(3600)).expect("list");
        assert!(Arc::ptr_eq(&first, &kept));
        let read = kept_or_read(&mut latest, Duration::ZERO).expect("list");
        assert!(!Arc::ptr_eq(&first, &read));
    }

    fn session(pid: u32, exe_name: Option<&str>) -> AudioSession {
        AudioSession {
            pid,
            exe_name: exe_name.map(str::to_owned),
            display_name: String::new(),
            device: String::new(),
            active: true,
            peak: 0.5,
        }
    }

    #[test]
    fn sessions_of_known_processes_do_not_read_the_processes_again() {
        let kept = Arc::new(browser_and_friends());
        let mut sessions = [session(1200, Some("chrome.exe"))];
        let used = name_owners(kept.clone(), &mut sessions, &mut HashSet::new(), || {
            panic!("read again")
        });
        assert!(Arc::ptr_eq(&used.expect("list"), &kept));
    }

    #[test]
    fn a_session_of_an_app_just_started_gets_its_name_from_a_new_list() {
        let kept = Arc::new(browser_and_friends());
        let mut after = browser_and_friends();
        after.push(process(3000, 900, "vlc.exe"));
        let after = Arc::new(after);
        let mut sessions = [session(1200, Some("chrome.exe")), session(3000, None)];
        let used = name_owners(kept, &mut sessions, &mut HashSet::new(), || {
            Ok(after.clone())
        });
        assert!(Arc::ptr_eq(&used.expect("list"), &after));
        let names = sessions.map(|session| session.exe_name.expect("name"));
        assert_eq!(names, ["chrome.exe", "vlc.exe"]);
    }

    #[test]
    fn a_session_left_by_a_closed_app_is_looked_for_only_once() {
        let kept = Arc::new(browser_and_friends());
        let mut ownerless = HashSet::new();
        let mut reads = 0;
        for _ in 0..3 {
            let mut sessions = [session(1200, Some("chrome.exe")), session(3000, None)];
            let used = name_owners(kept.clone(), &mut sessions, &mut ownerless, || {
                reads += 1;
                Ok(kept.clone())
            });
            assert!(used.is_ok());
        }
        assert_eq!(reads, 1);
        let mut started = [session(3000, None), session(1210, None)];
        name_owners(kept.clone(), &mut started, &mut ownerless, || {
            Ok(kept.clone())
        })
        .expect("list");
        assert_eq!(started[1].exe_name.as_deref(), Some("chrome.exe"));
    }

    #[test]
    fn process_tree_survives_pid_cycles() {
        let list = vec![process(10, 20, "a.exe"), process(20, 10, "b.exe")];
        assert_eq!(process_tree(&list, 10), HashSet::from([10, 20]));
    }
}

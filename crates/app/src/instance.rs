use std::cell::Cell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
    LRESULT, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, FindWindowW, GetWindowThreadProcessId, MSGFLT_ALLOW, RegisterClassExW,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA, WM_ENDSESSION, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_OVERLAPPED,
};
use windows::core::{Error, HSTRING, PCWSTR, Result};

const ARGUMENTS: usize = 1543;
const ANSWER_TIMEOUT_MS: u32 = 2_000;
const RETRY_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy)]
pub struct Handlers {
    pub opened_again: fn() -> bool,
    pub session_ended: fn(),
}

thread_local! {
    static HANDLERS: Cell<Option<Handlers>> = const { Cell::new(None) };
}

#[derive(Debug)]
pub enum Claim {
    First(Instance),
    HandedOver,
    Unanswered,
}

#[derive(Debug)]
pub struct Instance {
    _mutex: Option<Mutex>,
    window: Result<HWND>,
    open_to_all: Result<()>,
    pub alone: bool,
}

impl Instance {
    pub fn unreachable(&self) -> Option<&Error> {
        self.window
            .as_ref()
            .err()
            .or(self.open_to_all.as_ref().err())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if let Ok(window) = self.window {
            // SAFETY: the window was created by `listen` on this thread and is destroyed once.
            unsafe { DestroyWindow(window) }.ok();
        }
    }
}

#[derive(Debug)]
struct Mutex(HANDLE);

impl Drop for Mutex {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `open` and is closed once.
        unsafe { CloseHandle(self.0) }.ok();
    }
}

impl Mutex {
    // A first instance started as administrator refuses its mutex to the others.
    fn open(name: &HSTRING) -> Result<(Option<Self>, bool)> {
        // SAFETY: opens a named mutex without owning it, closed by `Mutex`.
        let mutex = match unsafe { CreateMutexW(None, false, name) } {
            Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                return Ok((None, true));
            }
            opened => opened?,
        };
        // SAFETY: reads the error left by the call just above.
        let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        Ok((Some(Self(mutex)), taken))
    }
}

// Same names as the versions built with Tauri: an old and a new PalaClips never run together.
struct Names {
    mutex: HSTRING,
    class: HSTRING,
    window: HSTRING,
}

impl Names {
    fn of(identifier: &str) -> Self {
        Self {
            mutex: format!("{identifier}-sim").into(),
            class: format!("{identifier}-sic").into(),
            window: format!("{identifier}-siw").into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Accepted,
    Refused,
    NoWindow,
}

pub fn claim(identifier: &str, handlers: Handlers, patience: Duration) -> Result<Claim> {
    let names = Names::of(identifier);
    let started = Instant::now();
    loop {
        let (mutex, taken) = Mutex::open(&names.mutex)?;
        let answer = taken.then(|| hand_over(&names));
        let waited_enough = match answer {
            None => true,
            Some(Answer::Accepted) => return Ok(Claim::HandedOver),
            Some(Answer::Refused) if started.elapsed() >= patience => {
                return Ok(Claim::Unanswered);
            }
            Some(Answer::Refused) => false,
            Some(Answer::NoWindow) => started.elapsed() >= patience / 5,
        };
        if waited_enough {
            HANDLERS.set(Some(handlers));
            let window = listen(&names);
            return Ok(Claim::First(Instance {
                _mutex: mutex,
                open_to_all: window
                    .as_ref()
                    .map_or(Ok(()), |window| open_to_all(*window)),
                window,
                alone: !taken,
            }));
        }
        // The first one may be closing: its mutex only disappears once nobody holds it.
        drop(mutex);
        std::thread::sleep(RETRY_EVERY);
    }
}

// The data of an app that may still be open must stay: what is not known counts as a no.
pub fn is_alone(claimed: &Result<Instance>) -> bool {
    claimed.as_ref().is_ok_and(|instance| instance.alone)
}

fn hand_over(names: &Names) -> Answer {
    // SAFETY: both names live until the call returns.
    let Ok(window) = (unsafe { FindWindowW(&names.class, &names.window) }) else {
        return Answer::NoWindow;
    };
    let mut process = 0;
    // SAFETY: `process` receives the identifier of the owner of the window.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if process != 0 {
        // SAFETY: lets the first instance bring its window to the front.
        unsafe { AllowSetForegroundWindow(process) }.ok();
    }
    let text = arguments();
    let data = COPYDATASTRUCT {
        dwData: ARGUMENTS,
        cbData: text.len() as u32,
        lpData: text.as_ptr().cast_mut().cast(),
    };
    let mut accepted = 0;
    // SAFETY: Windows copies `data` and `text`, alive until the call returns, like `accepted`.
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&raw const data) as isize),
            SMTO_ABORTIFHUNG,
            ANSWER_TIMEOUT_MS,
            Some(&mut accepted),
        )
    };
    if sent.0 != 0 && accepted != 0 {
        Answer::Accepted
    } else {
        Answer::Refused
    }
}

fn arguments() -> String {
    let folder = std::env::current_dir().unwrap_or_default();
    std::iter::once(folder.into_os_string())
        .chain(std::env::args_os())
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\0")
}

fn listen(names: &Names) -> Result<HWND> {
    // SAFETY: Windows copies both names, and `receive` lives as long as the program.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(receive),
            hInstance: module.into(),
            lpszClassName: PCWSTR(names.class.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(Error::from_thread());
        }
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            &names.class,
            &names.window,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
    }
}

// Windows drops the messages of a normal program to a window opened as administrator.
fn open_to_all(window: HWND) -> Result<()> {
    // SAFETY: the window was just created by this thread.
    unsafe { ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None) }
}

// Any program can write to this window, so the text is never read.
fn is_second_start(data: LPARAM) -> bool {
    // SAFETY: Windows gives a structure, valid until the answer, with every WM_COPYDATA.
    let data = unsafe { (data.0 as *const COPYDATASTRUCT).as_ref() };
    data.is_some_and(|data| data.dwData == ARGUMENTS)
}

extern "system" fn receive(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match (message, HANDLERS.get()) {
        (WM_COPYDATA, Some(handlers)) => {
            LRESULT((is_second_start(l) && (handlers.opened_again)()).into())
        }
        (WM_ENDSESSION, Some(handlers)) => {
            if w.0 != 0 {
                (handlers.session_ended)();
            }
            LRESULT(0)
        }
        // SAFETY: forwards the message Windows just gave to this window.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Security::{
        ACL, ACL_REVISION, InitializeAcl, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR,
        SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl,
    };
    use windows::Win32::System::SystemServices::SECURITY_DESCRIPTOR_REVISION;
    use windows::Win32::System::Threading::CreateEventW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SendMessageW,
    };

    use super::*;

    const PATIENCE: Duration = Duration::from_millis(500);

    thread_local! {
        static OPENED: Cell<u32> = const { Cell::new(0) };
        static ENDED: Cell<u32> = const { Cell::new(0) };
    }

    fn handlers(opened_again: fn() -> bool) -> Handlers {
        Handlers {
            opened_again,
            session_ended: || ENDED.set(ENDED.get() + 1),
        }
    }

    fn identifier(name: &str) -> String {
        format!("palaclips-test-{name}-{}", std::process::id())
    }

    fn first(identifier: &str, opened_again: fn() -> bool) -> Instance {
        match claim(identifier, handlers(opened_again), PATIENCE).expect("claim") {
            Claim::First(instance) => instance,
            other => panic!("{other:?}"),
        }
    }

    fn second(identifier: &str) -> &'static str {
        let identifier = identifier.to_owned();
        let second = std::thread::spawn(move || {
            match claim(&identifier, handlers(|| false), PATIENCE).expect("claim") {
                Claim::First(instance) if instance.alone => "first",
                Claim::First(_) => "first, with another one",
                Claim::HandedOver => "handed over",
                Claim::Unanswered => "unanswered",
            }
        });
        while !second.is_finished() {
            let mut message = MSG::default();
            // SAFETY: `message` receives the next message of this thread.
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                // SAFETY: dispatches the message just received.
                unsafe { DispatchMessageW(&message) };
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        second.join().expect("second")
    }

    #[test]
    fn a_second_start_hands_over_to_the_first() {
        let name = identifier("hands-over");
        let first = first(&name, || {
            OPENED.set(OPENED.get() + 1);
            true
        });
        assert!(first.alone && first.unreachable().is_none());
        assert_eq!(second(&name), "handed over");
        assert_eq!(OPENED.get(), 1);
    }

    #[test]
    fn a_first_instance_that_refuses_is_not_taken_for_a_success() {
        let name = identifier("refuses");
        let _first = first(&name, || false);
        assert_eq!(second(&name), "unanswered");
    }

    #[test]
    fn a_mutex_without_a_window_does_not_stop_the_start() {
        let name = identifier("no-window");
        let _mutex = Mutex::open(&Names::of(&name).mutex).expect("mutex");
        assert_eq!(second(&name), "first, with another one");
    }

    fn refused_mutex(identifier: &str) -> Mutex {
        let mut rights = ACL::default();
        let mut security = SECURITY_DESCRIPTOR::default();
        let descriptor = PSECURITY_DESCRIPTOR((&raw mut security).cast());
        // SAFETY: the list without any right and its descriptor outlive the creation of the mutex.
        let mutex = unsafe {
            InitializeAcl(&mut rights, size_of::<ACL>() as u32, ACL_REVISION).expect("acl");
            InitializeSecurityDescriptor(descriptor, SECURITY_DESCRIPTOR_REVISION)
                .expect("descriptor");
            SetSecurityDescriptorDacl(descriptor, true, Some(&rights), false).expect("dacl");
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            CreateMutexW(Some(&attributes), false, &Names::of(identifier).mutex)
        };
        Mutex(mutex.expect("mutex"))
    }

    #[test]
    fn a_refused_mutex_counts_as_taken() {
        let name = identifier("refused-mutex");
        let _mutex = refused_mutex(&name);
        assert_eq!(second(&name), "first, with another one");
    }

    #[test]
    fn a_first_instance_is_reached_behind_a_refused_mutex() {
        let name = identifier("refused-mutex-window");
        let _mutex = refused_mutex(&name);
        let first = first(&name, || true);
        assert!(!first.alone && first.unreachable().is_none());
        assert_eq!(second(&name), "handed over");
    }

    #[test]
    fn nothing_is_known_to_be_alone_after_a_claim_that_failed() {
        let name = identifier("alone");
        assert!(is_alone(&Ok(first(&name, || true))));

        let taken = identifier("not-alone");
        let _mutex = refused_mutex(&taken);
        assert!(!is_alone(&Ok(first(&taken, || true))));

        let broken = identifier("broken");
        let other_object = Names::of(&broken).mutex;
        // SAFETY: a named event, closed with this test, takes the name of the mutex.
        let event = unsafe { CreateEventW(None, false, false, &other_object) }.expect("event");
        let failed = claim(&broken, handlers(|| true), PATIENCE).map(|_| panic!("claimed"));
        assert!(!is_alone(&failed));
        // SAFETY: the event was opened just above and is closed once.
        unsafe { CloseHandle(event) }.expect("close");
    }

    #[test]
    fn the_place_is_free_again_once_the_first_is_closed() {
        let name = identifier("closed");
        drop(first(&name, || true));
        assert_eq!(second(&name), "first");
    }

    #[test]
    fn a_message_from_another_program_does_not_open_the_window() {
        let first = first(&identifier("foreign"), || {
            OPENED.set(OPENED.get() + 1);
            true
        });
        let window = *first.window.as_ref().expect("window");
        let send = |kind| {
            let data = COPYDATASTRUCT {
                dwData: kind,
                cbData: 0,
                lpData: std::ptr::null_mut(),
            };
            let data = LPARAM((&raw const data) as isize);
            // SAFETY: the window belongs to this thread and `data` outlives the call.
            unsafe { SendMessageW(window, WM_COPYDATA, None, Some(data)) }.0
        };
        assert_eq!((send(0), send(1542), OPENED.get()), (0, 0, 0));
        assert_eq!((send(ARGUMENTS), OPENED.get()), (1, 1));
    }

    #[test]
    fn a_second_start_gives_its_folder_then_its_arguments() {
        let text = arguments();
        let mut parts = text.split('\0');
        let folder = std::env::current_dir().expect("folder");
        assert_eq!(parts.next(), folder.to_str());
        let given: Vec<String> = std::env::args().collect();
        assert_eq!(parts.collect::<Vec<_>>(), given);
    }

    #[test]
    fn only_a_session_that_really_ends_stops_the_app() {
        let first = first(&identifier("session"), || true);
        let window = *first.window.as_ref().expect("window");
        for (ending, ended) in [(0, 0), (1, 1)] {
            // SAFETY: the window belongs to this thread and is still open.
            unsafe { SendMessageW(window, WM_ENDSESSION, Some(WPARAM(ending)), None) };
            assert_eq!(ENDED.get(), ended);
        }
    }

    #[test]
    fn the_names_are_those_of_the_tauri_version() {
        let config = include_str!("../../../app/src-tauri/tauri.conf.json");
        let identifier = crate::shell::APP_ID;
        assert!(config.contains(&format!("\"identifier\": \"{identifier}\"")));
        let names = Names::of(identifier);
        assert_eq!(names.mutex, "com.palawi.palaclips-sim");
        assert_eq!(names.class, "com.palawi.palaclips-sic");
        assert_eq!(names.window, "com.palawi.palaclips-siw");
        assert_eq!(ARGUMENTS, 1543);
    }
}

use std::io::{self, BufRead, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use palaclips_engine::encode::{EncoderTarget, Finding, FormatCapability, probe_formats};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
use windows::core::Owned;

pub const ARG: &str = "--probe-video-formats";
const PATIENCE: Duration = Duration::from_secs(45);
const STOPPING: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_millis(40);

type Line = Result<Finding, String>;

#[derive(Debug, Default, PartialEq)]
pub struct Measured {
    pub rows: Vec<FormatCapability>,
    pub complete: bool,
}

pub fn child() -> io::Result<()> {
    std::panic::set_hook(Box::new(|panic| {
        let _ = tell(&Err(panic.to_string()));
    }));
    let done = measure_here();
    if let Err(error) = &done {
        tell(&Err(error.to_string()))?;
    }
    done
}

fn measure_here() -> io::Result<()> {
    let target = serde_json::from_reader(io::stdin().lock().take(2048))?;
    let done = probe_formats(&target, |found| {
        let _ = tell(&Ok(found));
    });
    done.map_err(io::Error::other)
}

fn tell(line: &Line) -> io::Result<()> {
    let mut answer = io::stdout().lock();
    serde_json::to_writer(&mut answer, line)?;
    answer.write_all(b"\n")?;
    answer.flush()
}

#[derive(Debug, PartialEq)]
enum End {
    Finished,
    Cancelled,
    TooLong,
    Stuck,
    Failed(String),
}

// A driver can bring its process down: the formats told before that are kept.
pub fn measure(target: &EncoderTarget, cancelled: &AtomicBool) -> Measured {
    let asked = std::env::current_exe().and_then(|exe| {
        let mut command = Command::new(exe);
        command.arg(ARG);
        let request = serde_json::to_vec(target)?;
        run(command, &request, cancelled, PATIENCE)
    });
    let (encoder, card) = (target.name.as_str(), &target.adapter);
    let (answer, end) = asked.unwrap_or_else(|error| {
        let end = End::Failed(error.to_string());
        (Answer::default(), end)
    });
    let kept = answer.rows.len();
    for reason in answer.refused {
        tracing::info!(encoder, ?card, reason, "format left out");
    }
    let complete = end == End::Finished;
    if !complete && end != End::Cancelled || complete && kept == 0 {
        tracing::warn!(encoder, ?card, ?end, kept, "formats not all measured");
    }
    Measured {
        rows: answer.rows,
        complete,
    }
}

fn run(
    mut command: Command,
    request: &[u8],
    cancelled: &AtomicBool,
    patience: Duration,
) -> io::Result<(Answer, End)> {
    let mut child = command
        .creation_flags((CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS).0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let answer = Arc::new(Mutex::new(Answer::default()));
    let (lines, told) = (child.stdout.take().expect("piped answer"), answer.clone());
    let reader = std::thread::spawn(move || read(lines, &told));
    let end = supervise(&mut child, request, cancelled, patience);
    if !matches!(end, Ok(End::Finished))
        && let Err(error) = child.kill()
    {
        tracing::warn!(%error, "the measure of the formats was not stopped");
    }
    // A driver can hold the process: waiting for the end of its answer would never end.
    let gone = gone(&mut child, STOPPING)?;
    if gone {
        let _ = reader.join();
    }
    let mut answer = std::mem::take(&mut *held(&answer));
    let end = match answer.failure.take() {
        _ if !gone => End::Stuck,
        Some(reason) => End::Failed(reason),
        None => end?,
    };
    Ok((answer, end))
}

fn gone(child: &mut Child, patience: Duration) -> io::Result<bool> {
    let deadline = Instant::now() + patience;
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(CHECK_EVERY);
    }
    Ok(true)
}

fn supervise(
    child: &mut Child,
    request: &[u8],
    cancelled: &AtomicBool,
    patience: Duration,
) -> io::Result<End> {
    let _job = tied_to_this_process(child)?;
    let mut input = child.stdin.take().expect("piped request");
    if let Err(error) = input.write_all(request) {
        return Ok(End::Failed(error.to_string()));
    }
    drop(input);
    let deadline = Instant::now() + patience;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(if status.success() {
                End::Finished
            } else {
                End::Failed(status.to_string())
            });
        }
        if cancelled.load(Ordering::Relaxed) {
            return Ok(End::Cancelled);
        }
        if Instant::now() >= deadline {
            return Ok(End::TooLong);
        }
        std::thread::sleep(CHECK_EVERY);
    }
}

// Windows ends the measure with the application, even if it crashes: an update would find it open.
fn tied_to_this_process(child: &Child) -> io::Result<Owned<HANDLE>> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the job is owned here, the limits match their class and size, the child is alive.
    unsafe {
        let job = Owned::new(CreateJobObjectW(None, None)?);
        SetInformationJobObject(
            *job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle()))?;
        Ok(job)
    }
}

#[derive(Debug, Default, PartialEq)]
struct Answer {
    rows: Vec<FormatCapability>,
    refused: Vec<String>,
    failure: Option<String>,
}

fn held(answer: &Mutex<Answer>) -> MutexGuard<'_, Answer> {
    answer.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read(lines: impl Read, answer: &Mutex<Answer>) {
    for line in io::BufReader::new(lines).split(b'\n') {
        let mut answer = held(answer);
        match line.map(|line| serde_json::from_slice::<Line>(&line)) {
            Ok(Ok(Ok(Finding::Format(row)))) => row.keep_in(&mut answer.rows),
            Ok(Ok(Ok(Finding::Refused(reason)))) => answer.refused.push(reason),
            Ok(Ok(Err(reason))) => answer.failure = Some(reason),
            Ok(Err(error)) => {
                answer.failure.get_or_insert(error.to_string());
            }
            Err(error) => {
                answer.failure = Some(error.to_string());
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(depth: i32, width: Option<u32>) -> Line {
        Ok(Finding::Format(row(depth, width)))
    }

    fn row(depth: i32, width: Option<u32>) -> FormatCapability {
        FormatCapability {
            chroma: "4:2:0".into(),
            depth,
            width,
            height: width,
            full_frame: false,
        }
    }

    fn lines(lines: &[Line]) -> Vec<u8> {
        let lines = lines.iter().map(serde_json::to_string);
        let lines = lines.map(|line| line.expect("line") + "\n");
        lines.collect::<String>().into_bytes()
    }

    fn all_of(lines: &[u8]) -> Answer {
        let answer = Mutex::default();
        read(lines, &answer);
        answer.into_inner().expect("answer")
    }

    fn shell(script: &str) -> Command {
        let mut command = Command::new("cmd");
        command.raw_arg(format!("/d /c \"{script}\""));
        command
    }

    const LONG: &str = "ping -n 30 127.0.0.1 >nul";

    #[test]
    fn a_measure_given_up_or_too_long_is_stopped_at_once() {
        let started = Instant::now();
        let given_up = AtomicBool::new(true);
        let ended = run(shell(LONG), b"", &given_up, PATIENCE).expect("started");
        assert_eq!(ended, (Answer::default(), End::Cancelled));
        let wanted = AtomicBool::new(false);
        let patience = Duration::from_millis(200);
        let ended = run(shell(LONG), b"", &wanted, patience).expect("started");
        assert_eq!(ended, (Answer::default(), End::TooLong));
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn the_formats_told_before_a_crash_are_kept() {
        let reason = "4:4:4 in 8 bits: refused";
        let told = lines(&[
            told(8, None),
            told(8, Some(4096)),
            Ok(Finding::Refused(reason.into())),
            told(10, None),
        ]);
        let wanted = AtomicBool::new(false);
        let crash = shell("findstr .* & exit 3");
        let (answer, end) = run(crash, &told, &wanted, PATIENCE).expect("started");
        assert_eq!(answer.rows, [row(8, Some(4096)), row(10, None)]);
        assert_eq!(answer.refused, [reason]);
        assert!(matches!(end, End::Failed(_)), "{end:?}");
    }

    #[test]
    fn an_answer_cut_short_or_refused_says_why() {
        let mut cut = lines(&[told(8, None)]);
        cut.extend(b"{\"Ok\":{\"chroma\"");
        let answer = all_of(&cut);
        assert_eq!(answer.rows, [row(8, None)]);
        assert!(answer.failure.is_some());
        let refused = lines(&[Err("no such card".into())]);
        let failure = all_of(&refused).failure;
        assert_eq!(failure.as_deref(), Some("no such card"));
    }

    #[test]
    fn the_measure_ends_with_the_application() {
        let mut child = shell(LONG).stdin(Stdio::null()).spawn().expect("started");
        let job = tied_to_this_process(&child).expect("job");
        assert!(child.try_wait().expect("running").is_none());
        drop(job);
        assert!(gone(&mut child, Duration::from_secs(10)).expect("ended"));
    }
}

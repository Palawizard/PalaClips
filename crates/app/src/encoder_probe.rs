use std::io::{self, BufRead, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use palaclips_engine::encode::{EncoderTarget, FormatCapability, probe_formats};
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
const CHECK_EVERY: Duration = Duration::from_millis(40);

type Line = Result<FormatCapability, String>;

pub fn child() -> io::Result<()> {
    let target = serde_json::from_reader(io::stdin().lock().take(2048))?;
    let measured = probe_formats(&target, |row| {
        let _ = tell(&Ok(row));
    });
    if let Err(error) = &measured {
        tell(&Err(error.to_string()))?;
    }
    measured.map_err(io::Error::other)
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
    Failed(String),
}

// A driver can bring its process down: the formats told before that are kept.
pub fn measure(target: &EncoderTarget, cancelled: &AtomicBool) -> Vec<FormatCapability> {
    let asked = std::env::current_exe().and_then(|exe| {
        let mut command = Command::new(exe);
        command.arg(ARG);
        let request = serde_json::to_vec(target)?;
        run(command, &request, cancelled, PATIENCE)
    });
    let encoder = target.name.as_str();
    match asked {
        Ok((rows, End::Finished | End::Cancelled)) => rows,
        Ok((rows, end)) => {
            tracing::warn!(encoder, ?end, kept = rows.len(), "formats not all measured");
            rows
        }
        Err(error) => {
            tracing::warn!(encoder, %error, "formats not measured");
            Vec::new()
        }
    }
}

fn run(
    mut command: Command,
    request: &[u8],
    cancelled: &AtomicBool,
    patience: Duration,
) -> io::Result<(Vec<FormatCapability>, End)> {
    let mut child = command
        .creation_flags((CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS).0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let end = supervise(&mut child, request, cancelled, patience);
    if !matches!(end, Ok(End::Finished)) {
        let _ = child.kill();
    }
    child.wait()?;
    let (rows, refusal) = read(child.stdout.take().expect("piped answer"));
    Ok((rows, refusal.map_or(end?, End::Failed)))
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

fn read(answer: impl Read) -> (Vec<FormatCapability>, Option<String>) {
    let mut rows = Vec::new();
    let mut refusal = None;
    for line in io::BufReader::new(answer).split(b'\n') {
        match line.map(|line| serde_json::from_slice::<Line>(&line)) {
            Ok(Ok(Ok(row))) => row.keep_in(&mut rows),
            Ok(Ok(Err(reason))) => refusal = Some(reason),
            Ok(Err(error)) => refusal = Some(error.to_string()),
            Err(error) => {
                refusal = Some(error.to_string());
                break;
            }
        }
    }
    (rows, refusal)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (rows, end) = run(shell(LONG), b"", &given_up, PATIENCE).expect("started");
        assert_eq!((rows, end), (Vec::new(), End::Cancelled));
        let wanted = AtomicBool::new(false);
        let patience = Duration::from_millis(200);
        let (rows, end) = run(shell(LONG), b"", &wanted, patience).expect("started");
        assert_eq!((rows, end), (Vec::new(), End::TooLong));
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn the_formats_told_before_a_crash_are_kept() {
        let told = lines(&[Ok(row(8, None)), Ok(row(8, Some(4096))), Ok(row(10, None))]);
        let wanted = AtomicBool::new(false);
        let crash = shell("findstr .* & exit 3");
        let (rows, end) = run(crash, &told, &wanted, PATIENCE).expect("started");
        assert_eq!(rows, [row(8, Some(4096)), row(10, None)]);
        assert!(matches!(end, End::Failed(_)), "{end:?}");
    }

    #[test]
    fn an_answer_cut_short_or_refused_says_why() {
        let mut cut = lines(&[Ok(row(8, None))]);
        cut.extend(b"{\"Ok\":{\"chroma\"");
        let (rows, refusal) = read(cut.as_slice());
        assert_eq!(rows, [row(8, None)]);
        assert!(refusal.is_some());
        let refused = lines(&[Err("no such card".into())]);
        let expected = (Vec::new(), Some("no such card".to_owned()));
        assert_eq!(read(refused.as_slice()), expected);
    }
}

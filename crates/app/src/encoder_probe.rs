//! Keep driver state, temporary surfaces and codec failures out of the UI process.
use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use palaclips_engine::encode::{EncoderTarget, FormatCapability, probe_formats};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub const ARG: &str = "--probe-video-formats";

pub fn child() -> io::Result<()> {
    let input = io::stdin().lock().take(2048);
    let target = serde_json::from_reader(input)?;
    let rows = probe_formats(&target).map_err(io::Error::other)?;
    serde_json::to_writer(io::stdout().lock(), &rows)?;
    Ok(())
}

pub fn measure(
    target: &EncoderTarget,
    cancelled: &AtomicBool,
) -> io::Result<Vec<FormatCapability>> {
    let request = serde_json::to_vec(target)?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg(ARG)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut wait = || -> io::Result<()> {
        child
            .stdin
            .take()
            .expect("piped input")
            .write_all(&request)?;
        loop {
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(io::Error::other("encoder probe failed"))
                };
            }
            if cancelled.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return Err(io::ErrorKind::Interrupted.into());
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    };
    if let Err(error) = wait() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    // One encoder per process. Its compact set of unique chroma/depth pairs fits in the pipe.
    let output = child.stdout.take().expect("piped answer");
    Ok(serde_json::from_reader(output)?)
}

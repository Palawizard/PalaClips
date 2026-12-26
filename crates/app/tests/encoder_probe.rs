use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use palaclips_engine::encode::{EncoderTarget, Finding, capture_encoders};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

fn probe(request: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_palaclips"))
        .arg("--probe-video-formats")
        .env("PALACLIPS_CONFIG_DIR", env!("CARGO_TARGET_TMPDIR"))
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start encoder probe");
    let mut input = child.stdin.take().expect("request");
    input.write_all(request).expect("send target");
    drop(input);
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().expect("child").is_none() {
        if Instant::now() > deadline {
            child.kill().expect("stop");
            panic!("the encoder probe did not end");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("read answer")
}

fn lines(answer: &Output) -> Vec<Result<Finding, String>> {
    let lines = answer.stdout.split(|&byte| byte == b'\n');
    let lines = lines.filter(|line| !line.is_empty());
    lines
        .map(|line| serde_json::from_slice(line).expect("line"))
        .collect()
}

#[test]
fn a_request_that_cannot_be_measured_fails_with_its_reason() {
    let unreadable = probe(b"{");
    assert!(!unreadable.status.success());
    assert!(matches!(lines(&unreadable).as_slice(), [Err(_)]));
    let unknown = br#"{"adapter":null,"name":"no_such_encoder","codec":"h264"}"#;
    let refused = probe(unknown);
    assert!(!refused.status.success());
    let lines = lines(&refused);
    assert!(matches!(lines.as_slice(), [Err(reason)] if !reason.is_empty()));
}

#[test]
#[ignore = "requires Windows encoders and a display"]
fn encoder_probe_process_returns_the_selected_encoders_formats() {
    let encoders = capture_encoders().expect("enumerate");
    let targets: Vec<_> = encoders
        .iter()
        .filter_map(EncoderTarget::for_encoder)
        .collect();
    assert!(!targets.is_empty());
    for target in targets {
        let started = Instant::now();
        let answer = probe(&serde_json::to_vec(&target).expect("target"));
        let mut rows = Vec::new();
        for line in lines(&answer) {
            match line.expect("measured") {
                Finding::Format(row) => row.keep_in(&mut rows),
                Finding::Refused(reason) => println!("{} {reason}", target.name),
            }
        }
        let (name, took) = (&target.name, started.elapsed());
        println!("{name} {took:?} {} {rows:?}", answer.status);
        // A driver may crash on a later format: the one PalaClips records in is always measured.
        let recorded = rows
            .iter()
            .find(|row| row.chroma == "4:2:0" && row.depth == 8);
        let recorded = recorded.expect("4:2:0 in 8 bits");
        assert!(
            recorded.width.is_some() && recorded.height.is_some(),
            "{name}"
        );
        for row in rows {
            assert!(!row.full_frame || row.width.is_some() && row.height.is_some());
        }
    }
}

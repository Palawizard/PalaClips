//! Exercise the same hidden process and JSON boundary used by Hardware settings.
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use palaclips_engine::encode::{EncoderTarget, FormatCapability, capture_encoders};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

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
        let mut child = Command::new(env!("CARGO_BIN_EXE_palaclips"))
            .arg("--probe-video-formats")
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start encoder probe");
        serde_json::to_writer(child.stdin.take().expect("request"), &target).expect("send target");
        let answer = child.wait_with_output().expect("read answer");
        assert!(answer.status.success(), "{}", target.name);
        let rows: Vec<FormatCapability> = serde_json::from_slice(&answer.stdout).expect("formats");
        assert!(!rows.is_empty(), "{}", target.name);
        for (i, row) in rows.iter().enumerate() {
            assert!(row.depth > 0 && !row.chroma.is_empty());
            assert!(!row.full_frame || row.width.is_some() && row.height.is_some());
            assert!(
                !rows[..i]
                    .iter()
                    .any(|other| other.depth == row.depth && other.chroma == row.chroma)
            );
        }
    }
}

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use palaclips_app_core::testing::Scratch;
use serde_json::Value;

use super::super::testing::{INSTALLER, KEY, SIGNATURE};

const WRITTEN: &str = include_str!("../fixtures/latest-9.1.0.json");
const PUBLISHED: &str = include_str!("../fixtures/latest-1.5.3.json");
const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/update-manifest.mjs"
);

struct Written {
    problem: Option<String>,
    manifest: PathBuf,
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("json")
}

fn write(dir: &Scratch, bytes: &[u8], version: &str, key: &str) -> Written {
    let file = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let setup = file("PalaClips_9.1.0_x64-setup.exe");
    let notes = json(WRITTEN)["notes"].as_str().expect("notes").to_owned();
    fs::create_dir_all(&**dir).expect("folder");
    fs::write(&setup, bytes).expect("installer");
    fs::write(format!("{setup}.sig"), SIGNATURE).expect("signature");
    fs::write(file("notes.md"), notes + "\n").expect("notes");
    fs::write(file("key.pub"), key).expect("key");
    let answer = Command::new("node")
        .args([SCRIPT, "--installer", &setup, "--version", version])
        .args(["--base", "http://127.0.0.1:8765/"])
        .args(["--notes", &file("notes.md"), "--key", &file("key.pub")])
        .args(["--out", &file("latest.json")])
        .output()
        .expect("node");
    let problem = String::from_utf8_lossy(&answer.stderr).into_owned();
    Written {
        problem: (!answer.status.success()).then_some(problem),
        manifest: dir.join("latest.json"),
    }
}

fn is_a_date(text: &str) -> bool {
    let shape = |letter: char| if letter.is_ascii_digit() { '0' } else { letter };
    text.chars().map(shape).collect::<String>() == "0000-00-00T00:00:00.000Z"
}

fn names(value: &Value) -> Vec<&String> {
    value.as_object().expect("object").keys().collect()
}

#[test]
fn the_manifest_of_a_release_is_the_one_the_apps_are_tested_with() {
    let dir = Scratch::new("manifest-written");
    let written = write(&dir, INSTALLER, "9.1.0", KEY);
    assert_eq!(written.problem, None);
    let mut manifest = json(&fs::read_to_string(written.manifest).expect("manifest"));
    let mut expected = json(WRITTEN);
    let date = manifest["pub_date"].take();
    expected["pub_date"].take();
    assert_eq!(manifest, expected);
    assert!(is_a_date(date.as_str().expect("date")), "{date}");
}

#[test]
fn no_manifest_is_written_for_an_installer_that_an_app_would_refuse() {
    let mut changed = INSTALLER.to_vec();
    changed[0] ^= 1;
    let official = include_str!("../../../update-key.pub");
    for (bytes, version, key, reason) in [
        (&*changed, "9.1.0", KEY, "signature refusée"),
        (
            INSTALLER,
            "9.2.0",
            KEY,
            "signature faite pour une autre version",
        ),
        (INSTALLER, "9.1.0", official, "signé avec une autre clé"),
    ] {
        let dir = Scratch::new("manifest-refused");
        let refused = write(&dir, bytes, version, key);
        let problem = refused.problem.expect(reason);
        assert!(problem.contains(reason), "{problem}");
        assert!(!refused.manifest.exists());
    }
}

// The updater of the installed versions reads the published one: each of its fields has to stay.
#[test]
fn the_versions_built_with_tauri_find_every_field_they_read() {
    let (written, published) = (json(WRITTEN), json(PUBLISHED));
    assert_eq!(names(&written), names(&published));
    let platforms = &written["platforms"];
    assert_eq!(names(platforms), names(&published["platforms"]));
    assert_eq!(
        platforms["windows-x86_64"],
        platforms["windows-x86_64-nsis"]
    );
    let platform = "windows-x86_64";
    assert_eq!(
        names(&platforms[platform]),
        names(&published["platforms"][platform])
    );
    assert!(is_a_date(written["pub_date"].as_str().expect("date")));
}

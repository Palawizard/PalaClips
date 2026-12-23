use std::path::Path;

use tauri_winres::{VersionInfo, WindowsResource};

const ICON: &str = "../../app/src-tauri/icons/icon.ico";
const MANIFEST: &str = "palaclips.manifest";
const VERSION_ENV: &str = "PALACLIPS_BUILD_VERSION";
const UPDATE_KEY_ENV: &str = "PALACLIPS_BUILD_UPDATE_KEY";

fn main() {
    slint_build::compile("ui/main.slint").expect("slint");
    let version = setting(VERSION_ENV).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    println!("cargo:rustc-env=PALACLIPS_APP_VERSION={version}");
    let key = setting(UPDATE_KEY_ENV).unwrap_or_default();
    println!("cargo:rustc-env=PALACLIPS_APP_UPDATE_KEY={key}");
    describe_the_program(&version);
    // A new Windows does not have vcruntime140.dll: https://docs.rs/static_vcruntime
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        static_vcruntime::metabuild();
    }
}

// Only the update test sets them: it needs an older program, and a key it can sign with.
fn setting(name: &str) -> Option<String> {
    println!("cargo:rerun-if-env-changed={name}");
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn describe_the_program(version: &str) {
    for file in [ICON, MANIFEST] {
        println!("cargo:rerun-if-changed={file}");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = |file: &str| root.join(file).display().to_string();
    let mut resource = WindowsResource::new();
    resource
        .set_icon(&path(ICON))
        .set_manifest_file(&path(MANIFEST))
        .set("ProductName", "PalaClips")
        .set("FileDescription", "PalaClips")
        .set("CompanyName", "palawi")
        .set("OriginalFilename", "palaclips.exe")
        .set("FileVersion", version)
        .set("ProductVersion", version);
    let numbers = version_numbers(version);
    for field in [VersionInfo::FILEVERSION, VersionInfo::PRODUCTVERSION] {
        resource.set_version_info(field, numbers);
    }
    resource.compile().expect("resources of the program");
}

fn version_numbers(version: &str) -> u64 {
    let parts: Vec<u64> = version
        .split('.')
        .map(|part| part.parse::<u16>().expect("version: x.y.z").into())
        .collect();
    let [major, minor, patch] = parts[..] else {
        panic!("version: x.y.z, not {version}");
    };
    major << 48 | minor << 32 | patch << 16
}

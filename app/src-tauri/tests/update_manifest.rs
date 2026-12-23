use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use tauri::App;
use tauri::async_runtime::block_on;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::{Update, UpdaterExt};

const MANIFEST: &str = include_str!("../../../crates/app/src/updates/fixtures/latest-9.1.0.json");
const KEY: &str = include_str!("../../../crates/app/src/updates/fixtures/throwaway.pub");
const INSTALLER: &[u8] = include_bytes!("../../../crates/app/src/updates/fixtures/installer.txt");
const PUBLISHED_AT: &str = "http://127.0.0.1:8765";

fn serve(installer: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("port");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let manifest = MANIFEST.replace(PUBLISHED_AT, &base);
    std::thread::spawn(move || {
        for mut asked in listener.incoming().flatten() {
            let mut lines = BufReader::new(asked.try_clone().expect("socket")).lines();
            let first = lines.next().expect("request").expect("request");
            lines.find(|line| line.as_ref().is_ok_and(String::is_empty));
            let body = if first.contains("/PalaClips_9.1.0_x64-setup.exe") {
                installer
            } else {
                manifest.as_bytes()
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            asked.write_all(head.as_bytes()).expect("head");
            asked.write_all(body).expect("body");
        }
    });
    base
}

fn installed(version: &str, base: &str) -> App<MockRuntime> {
    let mut context = mock_context(noop_assets());
    context.package_info_mut().version = version.parse().expect("version");
    let updater = serde_json::json!({
        "pubkey": KEY.trim(),
        "endpoints": [format!("{base}/latest.json")],
    });
    let plugins = &mut context.config_mut().plugins.0;
    plugins.insert("updater".into(), updater);
    mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .expect("app")
}

fn found(app: &App<MockRuntime>) -> Option<Update> {
    let updater = app.updater_builder().build().expect("updater");
    block_on(updater.check()).expect("manifest")
}

#[test]
fn the_manifest_of_a_native_release_updates_the_installed_versions() {
    let app = installed("1.5.0", &serve(INSTALLER));
    let update = found(&app).expect("newer");
    assert_eq!(update.version, "9.1.0");
    assert!(update.body.as_deref().expect("notes").contains("Galerie"));
    assert!(update.date.is_some());
    let platforms = &update.raw_json["platforms"];
    assert_eq!(
        platforms["windows-x86_64"],
        platforms["windows-x86_64-nsis"]
    );
    let package = block_on(update.download(|_, _| {}, || {})).expect("signed");
    assert_eq!(package, INSTALLER);
}

#[test]
fn an_installer_changed_after_its_signature_is_refused() {
    let app = installed("1.5.0", &serve(b"not the same installer"));
    let update = found(&app).expect("newer");
    assert!(block_on(update.download(|_, _| {}, || {})).is_err());
}

#[test]
fn the_installed_version_is_not_offered_again() {
    let app = installed("9.1.0", &serve(INSTALLER));
    assert!(found(&app).is_none());
}

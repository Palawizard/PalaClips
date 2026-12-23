use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use palaclips_app_core::testing::TestApp;
use semver::Version;
use url::Url;

use super::feed::{LARGEST_FEED, Source};
use super::signature::Key;
use super::{Run, Updates};

pub const VERSION: Version = Version::new(9, 1, 0);
pub const INSTALLER: &[u8] = include_bytes!("fixtures/installer.txt");
// Made with `tauri signer` and a key that was thrown away.
pub const KEY: &str = include_str!("fixtures/throwaway.pub");
pub const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRTGcwdFpURWl5RjJjYmNrRDlFM21VZ2tBanpzT1JaczI0SzZkalZTS1RXSlBDWHMzU1JTbENzQTdjd04vMlp5MUtrcTM3NUFsQkYrNFJ6WWdpQkRBSzRGcGFyWFYvNWdVPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3OTcyNTY0CWZpbGU6UGFsYUNsaXBzXzkuMS4wX3g2NC1zZXR1cC5leGUJdmVyc2lvbjo5LjEuMAo2NURqYXE3Zjd3WHovTTdUVnJFRFFEaWdyckFMUjVCRWxJWDI1MUxqRDZSVlVuRXdOb1RNYWZlT29FQ0tPY3FqU3plMVU4RmhvUURGc3VJT1B0c2tCZz09Cg==";
// Made with another key that was thrown away: the signed comment names no version.
pub const UNNAMED_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXkKUldSZUgzNVRWLzg2NVNCUnl4N2RiNVRjRDd6MWRUU2JnQXFNTkZZQUtkLzUvbjQxN2tQNTJLMzQK";
pub const UNNAMED_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZQpSVVJlSDM1VFYvODY1WWduRng2Y2QwZEg5M3NzQ1pVdjR1QmJkNVpVQ3ZKRDVEa0J4YlFYU0l4RDJZNjNrVzJRQmVKN0lQS0VZQjJCYmo4M2dYUXNKUmtGeFYxUVNoSkF2UXc9CnRydXN0ZWQgY29tbWVudDogdGltZXN0YW1wOjE3OTc5NzI1NjQJZmlsZTpzZXR1cC5leGUKVEJteVZPYkZXVHR4alZ0aU5MU1k1bEd2K3JUOWRnQ0dNN0wxV0swalRkMW1YSGNMR3Fvd3IvK3lqanh5c3ZpV01KUEFRMGhPVnJpWXpSVnpyQUZUQWc9PQo=";

// Answers like the web site of the releases, on this computer only.
pub struct Server {
    base: Url,
    asked: Arc<Asked>,
}

#[derive(Default)]
struct Asked {
    held: Mutex<()>,
    feed_is_lost: AtomicBool,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("port");
        let address = listener.local_addr().expect("address");
        let base = Url::parse(&format!("http://{address}/")).expect("url");
        let asked = Arc::<Asked>::default();
        let (served, state) = (base.clone(), asked.clone());
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                drop(state.held.lock());
                let feed_is_lost = state.feed_is_lost.load(Ordering::Relaxed);
                // A client may leave before the end of its answer.
                let _ = answer(client, &served, feed_is_lost);
            }
        });
        Self { base, asked }
    }

    // Nothing is answered until this is dropped.
    pub fn hold(&self) -> MutexGuard<'_, ()> {
        self.asked.held.lock().expect("held")
    }

    pub fn lose_the_feed(&self) {
        self.asked.feed_is_lost.store(true, Ordering::Relaxed);
    }

    pub fn find_the_feed(&self) {
        self.asked.feed_is_lost.store(false, Ordering::Relaxed);
    }

    pub fn url(&self, path: &str) -> Url {
        self.base.join(path).expect("url")
    }

    pub fn source(&self, app: &TestApp) -> Source {
        Source {
            feed: self.url("latest.json"),
            key: Key::read(KEY).expect("key"),
            current: Version::new(9, 0, 0),
            folder: app.dir.join("updates"),
        }
    }

    pub fn updates(&self, app: &TestApp, run: Run) -> Arc<Updates> {
        Updates::new(&app.core, self.source(app), run)
    }
}

fn answer(asked: TcpStream, base: &Url, feed_is_lost: bool) -> std::io::Result<()> {
    let mut lines = BufReader::new(asked.try_clone()?).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    while lines
        .next()
        .transpose()?
        .is_some_and(|line| !line.is_empty())
    {}
    let (status, body) = match first.split(' ').nth(1).unwrap_or_default() {
        "/latest.json" if !feed_is_lost => ("200 OK", feed(base).into_bytes()),
        "/setup.exe" => ("200 OK", INSTALLER.to_vec()),
        "/endless.json" => ("200 OK", vec![b' '; LARGEST_FEED as usize + 1]),
        "/elsewhere" => ("302 Found\r\nLocation: /setup.exe", Vec::new()),
        _ => ("404 Not Found", Vec::new()),
    };
    let mut asked = asked;
    write!(
        asked,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    asked.write_all(&body)
}

fn feed(base: &Url) -> String {
    let platform = serde_json::json!({
        "signature": SIGNATURE,
        "url": base.join("setup.exe").expect("url"),
    });
    serde_json::json!({
        "version": VERSION.to_string(),
        "notes": "## Français\n\n- Galerie\n\n## English\n\n- Gallery",
        "pub_date": "2026-12-22T00:00:00Z",
        "platforms": { "windows-x86_64": platform },
    })
    .to_string()
}

impl Updates {
    pub fn wait(&self) {
        let working = std::mem::take(&mut *self.working.lock().expect("threads"));
        for thread in working {
            thread.join().expect("update");
        }
        crate::testing::main_thread::run();
    }
}

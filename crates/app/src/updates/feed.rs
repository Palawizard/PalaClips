use std::path::PathBuf;
use std::time::Duration;

use palaclips_app_core::updates::{endpoint_override, local_endpoint};
use semver::Version;
use serde::Deserialize;
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body};
use url::Url;

use super::problem::Problem;
use super::signature::Key;

const FEED: &str = "https://github.com/Palawizard/PalaClips/releases/latest/download/latest.json";
const PLATFORMS: [&str; 2] = ["windows-x86_64-nsis", "windows-x86_64"];
pub const LARGEST_FEED: u64 = 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(30);
const REDIRECTS: u32 = 5;

#[derive(Debug)]
pub struct Source {
    pub feed: Url,
    pub key: Key,
    pub current: Version,
    pub folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub notes: Option<String>,
    pub installer: Url,
    pub signature: String,
}

#[derive(Deserialize)]
struct Feed {
    version: String,
    notes: Option<String>,
    platforms: serde_json::Map<String, serde_json::Value>,
}

#[derive(Deserialize)]
struct Installer {
    signature: String,
    url: Url,
}

impl Source {
    pub fn new(key: Key, current: Version, folder: PathBuf) -> Self {
        let official = || Url::parse(FEED).expect("address of the releases");
        Self {
            feed: endpoint_override().unwrap_or_else(official),
            key,
            current,
            folder,
        }
    }

    fn is_local(&self) -> bool {
        local_endpoint(self.feed.as_str()).is_some()
    }

    // The local feed of a test never leads out of this computer, the other one never leaves HTTPS.
    fn may_download(&self, installer: &Url) -> bool {
        if self.is_local() {
            local_endpoint(installer.as_str()).is_some()
        } else {
            installer.scheme() == "https"
        }
    }

    fn agent(&self) -> Agent {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let local = self.is_local();
        let mut config = Agent::config_builder()
            .https_only(!local)
            .max_redirects(if local { 0 } else { REDIRECTS })
            .user_agent("PalaClips")
            .timeout_connect(Some(PATIENCE))
            .timeout_recv_response(Some(PATIENCE))
            .timeout_per_read(Some(PATIENCE))
            .tls_config(tls);
        if local {
            config = config.proxy(None);
        }
        config.build().new_agent()
    }

    pub fn get(&self, address: &Url) -> Result<Response<Body>, Problem> {
        let answer = self.agent().get(address.as_str()).call()?;
        // A redirection that is not followed comes back as an answer, not as an error.
        if answer.status().is_success() {
            Ok(answer)
        } else {
            Err(ureq::Error::StatusCode(answer.status().as_u16()).into())
        }
    }

    pub fn newer(&self) -> Result<Option<Release>, Problem> {
        let mut answer = self.get(&self.feed)?;
        let body = answer.body_mut().with_config().limit(LARGEST_FEED);
        let release = read(&body.read_to_string()?)?;
        if release.version <= self.current {
            return Ok(None);
        }
        if !self.may_download(&release.installer) {
            return Err(Problem::Unreadable(format!(
                "adresse refusée, {}",
                release.installer
            )));
        }
        Ok(Some(release))
    }
}

fn read(feed: &str) -> Result<Release, Problem> {
    let unreadable = |error: serde_json::Error| Problem::Unreadable(error.to_string());
    let mut feed: Feed = serde_json::from_str(feed).map_err(unreadable)?;
    let installer = PLATFORMS
        .iter()
        .find_map(|name| feed.platforms.remove(*name));
    let installer =
        installer.ok_or_else(|| Problem::Unreadable("aucun installeur pour Windows".into()))?;
    let installer: Installer = serde_json::from_value(installer).map_err(unreadable)?;
    let version = Version::parse(feed.version.trim_start_matches('v'))
        .map_err(|error| Problem::Unreadable(error.to_string()))?;
    Ok(Release {
        version,
        notes: feed.notes,
        installer: installer.url,
        signature: installer.signature,
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::{SIGNATURE, VERSION};
    use super::*;

    const PUBLISHED: &str = include_str!("fixtures/latest-1.5.3.json");

    fn source(feed: &str) -> Source {
        Source {
            feed: Url::parse(feed).expect("feed"),
            key: Key::official(),
            current: Version::new(1, 5, 2),
            folder: PathBuf::new(),
        }
    }

    #[test]
    fn the_feed_published_for_the_last_version_is_understood() {
        let release = read(PUBLISHED).expect("published feed");
        assert_eq!(release.version, Version::new(1, 5, 3));
        assert!(release.notes.expect("notes").contains("## English"));
        assert!(source(FEED).may_download(&release.installer));
        assert!(
            release
                .installer
                .path()
                .ends_with("/PalaClips_1.5.3_x64-setup.exe")
        );
    }

    #[test]
    fn the_feed_written_for_a_release_is_understood() {
        let release = read(include_str!("fixtures/latest-9.1.0.json")).expect("feed");
        assert_eq!(release.version, VERSION);
        assert_eq!(release.signature, SIGNATURE);
    }

    #[test]
    fn a_feed_without_what_is_needed_is_refused() {
        let feed = |version: &str, platforms: &str| {
            read(&format!(
                r#"{{"version":"{version}","platforms":{platforms}}}"#
            ))
        };
        let windows =
            r#"{"windows-x86_64":{"signature":"c2ln","url":"https://example.com/a.exe"}}"#;
        assert_eq!(
            feed("v2.0.0", windows).expect("a tag").version,
            Version::new(2, 0, 0)
        );
        for (version, platforms) in [
            ("2.0", windows),
            ("../2.0.0", windows),
            ("2.0.0", "{}"),
            ("2.0.0", r#"{"darwin-aarch64":{"signature":"","url":""}}"#),
            (
                "2.0.0",
                r#"{"windows-x86_64":{"url":"https://example.com/a.exe"}}"#,
            ),
            (
                "2.0.0",
                r#"{"windows-x86_64":{"signature":"c2ln","url":"a.exe"}}"#,
            ),
        ] {
            let refused = feed(version, platforms).expect_err(platforms);
            assert!(matches!(refused, Problem::Unreadable(_)), "{refused}");
        }
        assert!(matches!(read("<html>"), Err(Problem::Unreadable(_))));
    }

    #[test]
    fn only_https_is_followed_unless_the_feed_is_local() {
        let url = |url: &str| Url::parse(url).expect("url");
        let github = source(FEED);
        assert!(github.may_download(&url("https://github.com/a.exe")));
        assert!(!github.may_download(&url("http://github.com/a.exe")));
        assert!(!github.may_download(&url("http://127.0.0.1:8765/a.exe")));
        assert!(!github.may_download(&url("file:///C:/a.exe")));
        let refused = github.agent().get("http://127.0.0.1:9/a.exe").call();
        assert!(matches!(refused, Err(ureq::Error::RequireHttpsOnly(_))));
        let local = source("http://127.0.0.1:8765/latest.json");
        assert!(local.may_download(&url("http://127.0.0.1:8765/a.exe")));
        assert!(!local.may_download(&url("https://github.com/a.exe")));
    }
}

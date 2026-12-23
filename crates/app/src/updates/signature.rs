use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

use super::problem::Problem;
use crate::program;

const OFFICIAL_KEY: &str = include_str!("../../update-key.pub");
const VERSION_FIELD: &str = "version:";
const CHUNK: usize = 256 * 1024;

#[derive(Debug, Clone)]
pub struct Key(PublicKey);

impl Key {
    pub fn official() -> Self {
        Self::read(OFFICIAL_KEY).expect("public key of the releases")
    }

    pub fn of_this_build() -> Option<Self> {
        match program::UPDATE_KEY {
            "" => Some(Self::official()),
            key => Self::read(key),
        }
    }

    pub fn read(key: &str) -> Option<Self> {
        PublicKey::decode(&unwrapped(key)?).ok().map(Self)
    }
}

// Only what was checked can be started: nobody writes in the file as long as this is kept.
#[derive(Debug)]
pub struct Verified {
    path: PathBuf,
    _held: File,
}

impl Verified {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn unwrapped(text: &str) -> Option<String> {
    String::from_utf8(BASE64_STANDARD.decode(text.trim()).ok()?).ok()
}

fn refused(reason: impl ToString) -> Problem {
    Problem::Refused(reason.to_string())
}

pub fn verified(
    path: PathBuf,
    signature: &str,
    version: &Version,
    key: &Key,
) -> Result<Verified, Problem> {
    let signature = unwrapped(signature).ok_or_else(|| refused("signature illisible"))?;
    let signature = Signature::decode(&signature).map_err(refused)?;
    let mut held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&path)
        .map_err(Problem::on_disk)?;
    let mut check = key.0.verify_stream(&signature).map_err(refused)?;
    let mut chunk = vec![0; CHUNK];
    loop {
        match held.read(&mut chunk).map_err(Problem::on_disk)? {
            0 => break,
            read => check.update(&chunk[..read]),
        }
    }
    check.finalize().map_err(refused)?;
    let mut fields = signature.trusted_comment().split('\t');
    let signed = fields.find_map(|field| field.strip_prefix(VERSION_FIELD));
    // An older installer, signed as well, must not pass for the version that was announced.
    if signed != Some(version.to_string().as_str()) {
        return Err(refused(format!("signé pour la version {signed:?}")));
    }
    Ok(Verified { path, _held: held })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use palaclips_app_core::testing::TestApp;

    use super::super::testing::{
        INSTALLER, KEY, SIGNATURE, UNNAMED_KEY, UNNAMED_SIGNATURE, VERSION,
    };
    use super::*;

    // Built into every version since the first one: with another key they would refuse all updates.
    const KEY_OF_THE_INSTALLED_VERSIONS: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEQwRTA2RTIxNUJEQUI0NTYKUldSV3ROcGJJVzdnMEQ5Sm1aK1R2WXZMdUpCQUprTzMwZzVoWmVhNjZ1S0ZqMzE2K0NwdWt5RDIK";

    fn check(
        app: &TestApp,
        bytes: &[u8],
        signature: &str,
        version: &Version,
    ) -> Result<Verified, Problem> {
        let path = app.dir.join("setup.exe");
        fs::create_dir_all(&*app.dir).expect("folder");
        fs::write(&path, bytes).expect("installer");
        verified(path, signature, version, &Key::read(KEY).expect("key"))
    }

    #[test]
    fn the_official_key_is_the_one_of_the_installed_versions() {
        assert_eq!(OFFICIAL_KEY.trim_end(), KEY_OF_THE_INSTALLED_VERSIONS);
        assert_eq!(program::UPDATE_KEY, "", "built for a test of the updates");
    }

    #[test]
    fn an_installer_is_held_unchanged_once_it_is_checked() {
        let app = TestApp::new("signature-held");
        let installer = check(&app, INSTALLER, SIGNATURE, &VERSION).expect("signed");
        assert!(fs::write(installer.path(), b"other").is_err());
        assert!(fs::remove_file(installer.path()).is_err());
        assert_eq!(fs::read(installer.path()).expect("read"), INSTALLER);
    }

    #[test]
    fn an_installer_that_is_not_exactly_the_signed_one_is_refused() {
        let app = TestApp::new("signature-refused");
        let refusal = |bytes: &[u8], signature: &str, version: &Version| {
            let answer = check(&app, bytes, signature, version);
            matches!(answer, Err(Problem::Refused(_)))
        };
        let mut changed = INSTALLER.to_vec();
        changed[0] ^= 1;
        assert!(refusal(&changed, SIGNATURE, &VERSION));
        assert!(refusal(&INSTALLER[1..], SIGNATURE, &VERSION));
        assert!(refusal(b"", SIGNATURE, &VERSION));
        assert!(refusal(INSTALLER, "", &VERSION));
        assert!(refusal(INSTALLER, "bm90IGEgc2lnbmF0dXJl", &VERSION));
        assert!(refusal(INSTALLER, SIGNATURE, &Version::new(9, 2, 0)));
        let text = unwrapped(SIGNATURE).expect("text");
        let renamed = BASE64_STANDARD.encode(text.replace("version:9.1.0", "version:9.2.0"));
        assert!(refusal(INSTALLER, &renamed, &Version::new(9, 2, 0)));
    }

    #[test]
    fn an_installer_signed_without_its_version_is_refused() {
        let app = TestApp::new("signature-unnamed");
        let path = app.dir.join("setup.exe");
        fs::create_dir_all(&*app.dir).expect("folder");
        fs::write(&path, INSTALLER).expect("installer");
        let key = Key::read(UNNAMED_KEY).expect("key");
        let answer = verified(path, UNNAMED_SIGNATURE, &VERSION, &key);
        let Err(Problem::Refused(reason)) = answer else {
            panic!("{answer:?}");
        };
        assert_eq!(reason, "signé pour la version None");
    }

    #[test]
    fn an_installer_that_cannot_be_opened_is_not_told_as_a_lack_of_space() {
        let app = TestApp::new("signature-blocked");
        let path = app.dir.join("setup.exe");
        fs::create_dir_all(&*app.dir).expect("folder");
        let reason = || {
            let key = Key::read(KEY).expect("key");
            let answer = verified(path.clone(), SIGNATURE, &VERSION, &key);
            let told = answer.expect_err("blocked").localized();
            told.params["detail"]["code"].as_str().map(str::to_owned)
        };
        assert_eq!(reason().as_deref(), Some("update_blocked"), "removed");
        fs::write(&path, INSTALLER).expect("installer");
        let held = OpenOptions::new().read(true).share_mode(0).open(&path);
        let held = held.expect("held");
        assert_eq!(reason().as_deref(), Some("update_blocked"), "held");
        drop(held);
    }

    #[test]
    fn a_signature_of_another_key_is_refused() {
        let app = TestApp::new("signature-key");
        let path = app.dir.join("setup.exe");
        fs::create_dir_all(&*app.dir).expect("folder");
        fs::write(&path, INSTALLER).expect("installer");
        let answer = verified(path, SIGNATURE, &VERSION, &Key::official());
        assert!(matches!(answer, Err(Problem::Refused(_))));
    }
}

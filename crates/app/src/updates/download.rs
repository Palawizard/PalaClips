use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use super::feed::{Release, Source};
use super::problem::Problem;

const LARGEST_INSTALLER: u64 = 400 * 1024 * 1024;
const CHUNK: usize = 256 * 1024;

// What an update leaves behind: its installer cannot remove itself while it runs.
pub fn clean(folder: &Path) {
    if let Err(error) = fs::remove_dir_all(folder)
        && error.kind() != ErrorKind::NotFound
    {
        tracing::warn!(%error, "ancien installeur non effacé");
    }
}

pub fn installer(
    source: &Source,
    release: &Release,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf, Problem> {
    download(source, release, LARGEST_INSTALLER, progress)
}

fn download(
    source: &Source,
    release: &Release,
    largest: u64,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf, Problem> {
    clean(&source.folder);
    fs::create_dir_all(&source.folder).map_err(Problem::on_disk)?;
    let name = format!("PalaClips_{}_x64-setup.exe", release.version);
    let path = source.folder.join(name);
    let mut file = File::create_new(&path).map_err(Problem::on_disk)?;
    let mut answer = source.get(&release.installer)?;
    let total = answer.body().content_length();
    let mut body = answer.body_mut().with_config().limit(largest).reader();
    let mut chunk = vec![0; CHUNK];
    let mut received = 0;
    loop {
        let read = body.read(&mut chunk).map_err(ureq::Error::from)?;
        if read == 0 {
            break;
        }
        file.write_all(&chunk[..read]).map_err(Problem::on_disk)?;
        received += read as u64;
        progress(received, total);
    }
    file.sync_all().map_err(Problem::on_disk)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use palaclips_app_core::testing::TestApp;

    use super::super::testing::{INSTALLER, Server, VERSION};
    use super::*;

    #[test]
    fn an_installer_arrives_whole_in_a_folder_that_was_emptied() {
        let app = TestApp::new("download-whole");
        let server = Server::start();
        let source = server.source(&app);
        fs::create_dir_all(&source.folder).expect("folder");
        fs::write(source.folder.join("old.exe"), b"old").expect("old");
        let release = source.newer().expect("feed").expect("newer");
        let mut seen = Vec::new();
        let path = installer(&source, &release, |received, total| {
            seen.push((received, total));
        });
        let path = path.expect("downloaded");
        assert_eq!(fs::read(&path).expect("read"), INSTALLER);
        assert_eq!(
            path.file_name().expect("name"),
            format!("PalaClips_{VERSION}_x64-setup.exe").as_str()
        );
        assert_eq!(fs::read_dir(&source.folder).expect("folder").count(), 1);
        let whole = INSTALLER.len() as u64;
        assert_eq!(seen.last(), Some(&(whole, Some(whole))));
        clean(&source.folder);
        assert!(!source.folder.exists());
    }

    #[test]
    fn an_old_installer_that_is_held_is_not_told_as_a_lack_of_space() {
        let app = TestApp::new("download-held");
        let server = Server::start();
        let source = server.source(&app);
        let release = source.newer().expect("feed").expect("newer");
        let path = installer(&source, &release, |_, _| {}).expect("downloaded");
        let held = OpenOptions::new().read(true).share_mode(0).open(path);
        let held = held.expect("held");
        let refused = installer(&source, &release, |_, _| {});
        let told = refused.expect_err("held").localized();
        assert_eq!(told.params["detail"]["code"], "update_blocked");
        drop(held);
    }

    #[test]
    fn an_installer_larger_than_the_limit_is_given_up() {
        let app = TestApp::new("download-limit");
        let server = Server::start();
        let source = server.source(&app);
        let release = source.newer().expect("feed").expect("newer");
        let refused = download(&source, &release, INSTALLER.len() as u64 - 1, |_, _| {});
        assert!(matches!(
            refused,
            Err(Problem::Answered(ureq::Error::BodyExceedsLimit(_)))
        ));
    }

    #[test]
    fn a_local_server_cannot_send_somewhere_else() {
        let app = TestApp::new("download-redirect");
        let server = Server::start();
        let source = server.source(&app);
        let mut release = source.newer().expect("feed").expect("newer");
        release.installer = server.url("elsewhere");
        let refused = installer(&source, &release, |_, _| {});
        assert!(matches!(
            refused,
            Err(Problem::Answered(ureq::Error::StatusCode(302)))
        ));
        release.installer = server.url("missing");
        let refused = installer(&source, &release, |_, _| {});
        assert!(matches!(
            refused,
            Err(Problem::Answered(ureq::Error::StatusCode(404)))
        ));
    }
}

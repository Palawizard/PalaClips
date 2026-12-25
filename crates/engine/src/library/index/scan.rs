use std::fs::{DirEntry, File};
use std::io::{ErrorKind, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use windows::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, FILE_SHARE_DELETE, FILE_SHARE_READ,
};

pub(super) struct Scanned {
    pub(super) path: PathBuf,
    pub(super) modified_ms: u64,
    pub(super) size_bytes: u64,
}

pub(in crate::library) fn is_clip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
        && !path
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy().ends_with(".part"))
}

#[derive(Default)]
pub(super) struct Scan {
    pub(super) files: Vec<Scanned>,
    unreadable: Vec<PathBuf>,
    // Only at the root of a drive, "WindowsApps" for one: this account has no right to read them.
    pub(super) denied: Vec<PathBuf>,
    // The first file or folder that hides clips from a quota.
    pub(super) hidden: Option<PathBuf>,
}

impl Scan {
    pub(super) fn of(root: &Path) -> std::io::Result<Self> {
        Self::read_all(root, root.parent().is_none())
    }

    pub(super) fn read_all(root: &Path, is_a_drive: bool) -> std::io::Result<Self> {
        let mut scan = Self::default();
        for folder in scan.read(root)? {
            if let Err(error) = scan.read(&folder.path())
                && error.kind() != ErrorKind::NotFound
            {
                if !is_protected_by_windows(&folder) {
                    if is_a_drive && error.kind() == ErrorKind::PermissionDenied {
                        scan.denied.push(folder.path());
                    } else {
                        scan.hidden.get_or_insert(folder.path());
                    }
                }
                scan.skip(folder.path(), &error);
            }
        }
        Ok(scan)
    }

    fn read(&mut self, dir: &Path) -> std::io::Result<Vec<DirEntry>> {
        let mut folders = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                folders.push(entry);
            } else if is_clip(&path) {
                match entry.metadata() {
                    Ok(metadata) => self.files.push(Scanned {
                        modified_ms: modified_ms(&metadata),
                        size_bytes: metadata.len(),
                        path,
                    }),
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => {
                        self.hidden.get_or_insert(path.clone());
                        self.skip(path, &error);
                    }
                }
            }
        }
        Ok(folders)
    }

    fn skip(&mut self, path: PathBuf, error: &std::io::Error) {
        tracing::warn!(%error, path = %path.display(), "can not be read, clip index kept as it is");
        self.unreadable.push(path);
    }

    pub(super) fn proves_gone(&self, path: &Path) -> bool {
        !self
            .unreadable
            .iter()
            .any(|unreadable| path.starts_with(unreadable))
    }
}

// A drive used as the clips folder has some that nobody can read, "System Volume Information" for one.
fn is_protected_by_windows(folder: &DirEntry) -> bool {
    const HIDDEN_AND_SYSTEM: u32 = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
    folder
        .metadata()
        .is_ok_and(|metadata| metadata.file_attributes() & HIDDEN_AND_SYSTEM == HIDDEN_AND_SYSTEM)
}

// Keeps writers away: a file that opens this way has nobody left to finish it.
fn open_alone(path: &Path) -> std::io::Result<File> {
    File::options()
        .read(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0)
        .open(path)
}

// Nothing is read: a clip that OneDrive keeps online would be downloaded.
pub(super) fn is_being_written(path: &Path) -> bool {
    open_alone(path).is_err_and(|error| is_used_by_another(&error))
}

pub(super) fn hold(path: &Path) -> std::io::Result<(File, Scanned)> {
    let mut file = open_alone(path)?;
    std::io::copy(&mut file.by_ref().take(1), &mut std::io::sink())?;
    let metadata = file.metadata()?;
    let scanned = Scanned {
        modified_ms: modified_ms(&metadata),
        size_bytes: metadata.len(),
        path: path.to_path_buf(),
    };
    Ok((file, scanned))
}

pub(super) fn is_used_by_another(error: &std::io::Error) -> bool {
    [ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION]
        .iter()
        .any(|code| error.raw_os_error() == Some(code.0 as i32))
}

pub(super) fn modified_ms(metadata: &std::fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64)
}

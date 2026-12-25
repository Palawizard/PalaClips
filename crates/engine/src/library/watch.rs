use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, unbounded};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::config::DISK_FOLDER;
use crate::error::{EngineError, Result};

const QUIET: Duration = Duration::from_millis(1_500);

pub struct LibraryWatch {
    _watcher: RecommendedWatcher,
}

impl std::fmt::Debug for LibraryWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryWatch").finish_non_exhaustive()
    }
}

pub fn watch(
    root: &Path,
    on_change: impl Fn(Vec<PathBuf>) + Send + 'static,
) -> Result<LibraryWatch> {
    std::fs::create_dir_all(root)?;
    let (changes, received) = unbounded::<PathBuf>();
    let watched = root.to_owned();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event {
            for path in event.paths {
                if !is_the_buffer(&watched, &path) {
                    changes.send(path).ok();
                }
            }
        }
    })
    .map_err(watch_error)?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .map_err(watch_error)?;
    std::thread::Builder::new()
        .name("palaclips-library-watch".into())
        .spawn(move || {
            while let Ok(first) = received.recv() {
                let mut batch = BTreeSet::from([first]);
                loop {
                    match received.recv_timeout(QUIET) {
                        Ok(path) => {
                            batch.insert(path);
                        }
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => {
                            on_change(batch.into_iter().collect());
                            return;
                        }
                    }
                }
                on_change(batch.into_iter().collect());
            }
        })?;
    Ok(LibraryWatch { _watcher: watcher })
}

// The buffer may be in the folder of the clips, where it writes all the time.
fn is_the_buffer(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .any(|part| part.as_os_str() == DISK_FOLDER)
}

fn watch_error(error: notify::Error) -> EngineError {
    EngineError::Library(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_arrive_together_once_the_folder_is_quiet() {
        let parent = std::env::temp_dir()
            .join("palaclips-watch-tests")
            .join(std::process::id().to_string());
        let dir = parent.join(DISK_FOLDER);
        std::fs::remove_dir_all(&parent).ok();
        std::fs::create_dir_all(&dir).expect("dir");
        let (batches, received) = unbounded();
        let watch = watch(&dir, move |paths| {
            batches.send(paths).ok();
        })
        .expect("watch");
        let buffer = dir.join(DISK_FOLDER).join("0");
        std::fs::create_dir_all(&buffer).expect("buffer");
        std::fs::write(buffer.join("00000000.seg"), b"image").expect("write");
        std::fs::write(dir.join("a.mp4"), b"a").expect("write");
        std::fs::write(dir.join("b.mp4"), b"b").expect("write");
        let batch = received
            .recv_timeout(Duration::from_secs(10))
            .expect("one batch");
        assert!(
            batch.contains(&dir.join("a.mp4")) && batch.contains(&dir.join("b.mp4")),
            "{batch:?}"
        );
        assert!(
            !batch.iter().any(|path| is_the_buffer(&dir, path)),
            "{batch:?}"
        );
        drop(watch);
        std::fs::remove_dir_all(&parent).ok();
    }
}

use std::path::PathBuf;

use crate::config::{ReplaySettings, ReplayStorage, buffer_folder_in};
use crate::error::Result;
use crate::events::{ALERT_REPLAY_FOLDER, EngineEvent, Localized, Severity};
use crate::replay::Spool;

#[derive(Debug, Default)]
pub(super) struct Buffer {
    pub(super) spool: Option<Spool>,
    pub(super) alert: Option<EngineEvent>,
}

impl Buffer {
    pub(super) fn open(
        replay: &ReplaySettings,
        default_dir: impl FnOnce() -> Result<PathBuf>,
    ) -> Result<Self> {
        if replay.storage == ReplayStorage::Ram {
            return Ok(Self::default());
        }
        let Some(chosen) = &replay.disk_dir else {
            return Ok(Self {
                spool: Some(Spool::new(&default_dir()?)?),
                alert: None,
            });
        };
        // A chosen folder that is gone is not made again: its drive may be another one now.
        let opened = std::fs::metadata(chosen)
            .map_err(Into::into)
            .and_then(|_| Spool::new(&buffer_folder_in(chosen)));
        match opened {
            Ok(spool) => Ok(Self {
                spool: Some(spool),
                alert: None,
            }),
            Err(error) => {
                tracing::warn!(%error, dir = %chosen.display(), "buffer folder refused, default one used");
                Ok(Self {
                    spool: Some(Spool::new(&default_dir()?)?),
                    alert: Some(refused(chosen.display().to_string())),
                })
            }
        }
    }
}

fn refused(path: String) -> EngineEvent {
    EngineEvent::Alert {
        severity: Severity::Warning,
        message: format!("{path} can not hold the replay buffer: the default folder is used."),
        text: Localized::new(ALERT_REPLAY_FOLDER).with("path", path),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::clock::Hns;
    use crate::replay::packet;

    struct Bench(PathBuf);

    impl Drop for Bench {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    impl Bench {
        fn new(name: &str) -> Self {
            let name = format!("palaclips-buffer-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(dir.join("chosen")).expect("folder");
            Self(dir)
        }

        fn chosen(&self) -> PathBuf {
            self.0.join("chosen")
        }

        fn default_dir(&self) -> PathBuf {
            self.0.join("default")
        }

        fn open(&self, disk_dir: Option<PathBuf>) -> Buffer {
            let replay = ReplaySettings {
                storage: ReplayStorage::Disk,
                disk_dir,
                ..ReplaySettings::default()
            };
            Buffer::open(&replay, || Ok(self.default_dir())).expect("buffer")
        }
    }

    fn files_under(dir: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let paths = entries.map(|entry| entry.expect("entry").path());
        paths
            .flat_map(|path| match path.is_dir() {
                true => files_under(&path),
                false => vec![path],
            })
            .filter(|path| path.extension().is_some_and(|kind| kind == "seg"))
            .collect()
    }

    fn store(buffer: &mut Buffer) -> crate::replay::ReplayPacket {
        let spool = buffer.spool.as_mut().expect("spool");
        let stored = spool.store(packet(b"image", 0), Hns(0), true);
        stored.expect("stored")
    }

    #[test]
    fn the_segments_go_to_the_chosen_folder_and_nothing_to_the_default_one() {
        let bench = Bench::new("chosen");
        let mut buffer = bench.open(Some(bench.chosen()));
        assert!(buffer.alert.is_none());
        let stored = store(&mut buffer);
        assert_eq!(files_under(&bench.chosen()).len(), 1);
        assert!(!bench.default_dir().exists());
        drop((stored, buffer));
        assert!(files_under(&bench.chosen()).is_empty());
    }

    #[test]
    fn a_segment_file_of_the_user_is_never_deleted() {
        let bench = Bench::new("kept");
        let own = bench.chosen().join("00000000.seg");
        std::fs::write(&own, "mine").expect("file");
        for disk_dir in [Some(bench.chosen()), None, Some(bench.chosen())] {
            let mut buffer = bench.open(disk_dir);
            drop((store(&mut buffer), buffer));
            assert_eq!(std::fs::read(&own).expect("kept"), b"mine");
        }
    }

    #[test]
    fn a_folder_that_is_gone_or_refused_leaves_the_default_one_and_an_alert() {
        let bench = Bench::new("gone");
        let file = bench.0.join("file");
        std::fs::write(&file, "").expect("file");
        for refused in [bench.0.join("gone"), file] {
            let mut buffer = bench.open(Some(refused.clone()));
            let Some(EngineEvent::Alert { text, .. }) = &buffer.alert else {
                panic!("{:?}", buffer.alert);
            };
            assert_eq!(text.code, ALERT_REPLAY_FOLDER);
            assert_eq!(text.params["path"], *refused.to_string_lossy());
            let stored = store(&mut buffer);
            assert_eq!(files_under(&bench.default_dir()).len(), 1);
            drop((stored, buffer));
        }
        assert!(!bench.0.join("gone").exists());
    }

    #[test]
    fn a_replay_in_memory_opens_no_folder() {
        let replay = ReplaySettings {
            disk_dir: Some("Z:\\gone".into()),
            ..ReplaySettings::default()
        };
        let buffer = Buffer::open(&replay, || panic!("no folder is needed")).expect("buffer");
        assert!(buffer.spool.is_none() && buffer.alert.is_none());
    }
}

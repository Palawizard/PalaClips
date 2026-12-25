use std::sync::atomic::{AtomicU32, Ordering};

use palaclips_engine::events::Localized;

use crate::compress::{Asked, CompressJob, JobState};
use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::compress::progress;
use crate::view::drafts::file_name;
use crate::view::format::bytes;

static NEXT_TICKET: AtomicU32 = AtomicU32::new(1);

// A compression asked from the player, which stays open and follows it in the queue.
#[derive(Debug, Default)]
pub struct Sharing {
    asked: Option<Asked>,
    job: Option<CompressJob>,
    cancelled: bool,
    refused: Option<Localized>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SharingLine {
    pub running: bool,
    // Other files go first.
    pub waits: bool,
    pub done: f64,
    pub percent: String,
    pub result: String,
    pub stopped: String,
    pub trouble: String,
}

impl Sharing {
    pub fn started(copies: bool) -> Self {
        let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
        Self {
            asked: Some(Asked { ticket, copies }),
            ..Self::default()
        }
    }

    pub fn asked(&self) -> Option<Asked> {
        self.asked
    }

    pub fn running(&self) -> bool {
        let ended = self.job.as_ref().is_some_and(CompressJob::is_finished);
        self.asked.is_some() && self.refused.is_none() && !ended
    }

    pub fn follows(&self, job: &CompressJob) -> bool {
        self.asked.is_some() && self.asked == job.asked
    }

    // Gives back a job to cancel: someone may cancel before it has a number.
    pub fn moved(&mut self, job: &CompressJob) -> Option<u32> {
        let ends = job.is_finished();
        self.job = Some(job.clone());
        if ends {
            self.cancelled = false;
        }
        self.cancelled.then_some(job.id)
    }

    pub fn refused(&mut self, error: Localized) {
        self.refused = Some(error);
    }

    pub fn cancel(&mut self) -> Option<u32> {
        self.cancelled = true;
        self.job.as_ref().map(|job| job.id)
    }

    pub fn finished(&self) -> Option<u32> {
        let job = self.job.as_ref()?;
        matches!(job.state, JobState::Done { .. }).then_some(job.id)
    }

    // The file of a copy is only there for the clipboard.
    pub fn can_be_shown(&self) -> bool {
        self.finished().is_some() && self.asked.is_some_and(|asked| !asked.copies)
    }

    pub fn line(&self, language: Language) -> SharingLine {
        let mut line = SharingLine {
            running: self.running(),
            ..SharingLine::default()
        };
        if let Some(error) = &self.refused {
            line.trouble = message(language, error);
        }
        let Some(job) = &self.job else {
            return line;
        };
        match &job.state {
            JobState::Queued => line.waits = true,
            JobState::Running { attempt, fraction } => {
                line.done = *fraction;
                line.percent = progress(language, *attempt, *fraction).percent;
            }
            JobState::Done {
                path,
                bytes: size,
                warnings,
                ..
            } => {
                line.result = self.result(language, path, *size);
                let warnings = warnings.iter().map(|warning| message(language, warning));
                line.trouble = warnings.collect::<Vec<_>>().join("\n");
            }
            JobState::Failed { error } => line.trouble = message(language, error),
            JobState::Cancelled => line.stopped = text(language, "sharing.cancelled"),
        }
        line
    }

    fn result(&self, language: Language, path: &str, size: u64) -> String {
        let key = if self.can_be_shown() {
            "sharing.saved"
        } else {
            "sharing.copied"
        };
        let params = [
            ("name", file_name(path).into()),
            ("size", bytes(language, size, 1).into()),
        ];
        phrase(language, key, &params)
    }
}

pub fn progress_label(language: Language, sharing: &Sharing) -> String {
    let key = if sharing.running() {
        "sharing.progress"
    } else {
        "export.progress"
    };
    text(language, key)
}

#[cfg(test)]
mod tests {
    use palaclips_engine::library::{CompressCodec, CompressPlan};

    use super::*;

    fn job(sharing: &Sharing, state: JobState) -> CompressJob {
        CompressJob {
            id: 1,
            source: r"C:\Clips\ace.mp4".into(),
            target_bytes: 20_000_000,
            codec: CompressCodec::H264,
            plan: CompressPlan {
                width: 1920,
                height: 1080,
                fps: 60,
                video_kbps: 4000,
                audio_kbps: 128,
                audio_tracks: 1,
                copy_bytes: None,
            },
            asked: sharing.asked(),
            state,
        }
    }

    fn done() -> JobState {
        JobState::Done {
            path: r"C:\Clips\ace_20MB.mp4".into(),
            bytes: 9_800_000,
            attempts: 1,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn a_compression_is_followed_by_who_asked_for_it_only() {
        let (first, second) = (Sharing::started(true), Sharing::started(true));
        let queued = job(&first, JobState::Queued);
        assert!(first.follows(&queued) && !second.follows(&queued));
        assert!(!Sharing::default().follows(&job(&Sharing::default(), JobState::Queued)));
        assert!(!Sharing::default().running());
    }

    #[test]
    fn a_compression_is_running_until_its_end_and_says_what_it_made() {
        for (copies, result) in [
            (true, "Compressé et copié : ace_20MB.mp4 (9,3 Mo)"),
            (false, "Compressé : ace_20MB.mp4 (9,3 Mo)"),
        ] {
            let mut sharing = Sharing::started(copies);
            assert!(sharing.running());
            sharing.moved(&job(&sharing, JobState::Queued));
            assert!(sharing.line(Language::Fr).waits);
            let half = JobState::Running {
                attempt: 1,
                fraction: 0.5,
            };
            sharing.moved(&job(&sharing, half));
            let line = sharing.line(Language::Fr);
            assert!(line.running && !line.waits);
            assert_eq!(line.done, 0.5);
            sharing.moved(&job(&sharing, done()));
            assert_eq!(sharing.line(Language::Fr).result, result);
            assert!(!sharing.running() && sharing.finished().is_some());
            assert_eq!(sharing.can_be_shown(), !copies);
        }
    }

    #[test]
    fn a_compression_cancelled_before_it_has_a_number_is_cancelled_with_it() {
        let mut sharing = Sharing::started(true);
        assert_eq!(sharing.cancel(), None);
        let queued = job(&sharing, JobState::Queued);
        assert_eq!(sharing.moved(&queued), Some(queued.id));
        sharing.moved(&job(&sharing, JobState::Cancelled));
        let line = sharing.line(Language::Fr);
        assert_eq!(line.stopped, "Compression annulée.");
        assert_eq!((line.result, line.trouble), Default::default());
        assert!(!sharing.running());
        assert_eq!(sharing.moved(&queued), None, "tried again from the queue");
        assert!(sharing.running());
    }

    #[test]
    fn a_compression_that_fails_or_does_not_start_says_why() {
        let mut sharing = Sharing::started(false);
        sharing.refused(Localized::new("disk_full"));
        assert!(!sharing.running() && !sharing.line(Language::Fr).trouble.is_empty());
        let mut sharing = Sharing::started(false);
        let error = Localized::new("over_target");
        sharing.moved(&job(&sharing, JobState::Failed { error }));
        assert!(!sharing.running() && !sharing.line(Language::Fr).trouble.is_empty());
        assert_eq!(sharing.finished(), None);
    }
}

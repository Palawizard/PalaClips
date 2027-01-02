use crate::compress::{Asked, CompressJob};
use crate::i18n::{Language, phrase};
use crate::view::drafts::file_name;
use crate::view::sharing::Sharing;
use crate::view::work::WorkLine;

// What the line says: the clip on its way, then how it ended.
pub fn told(line: &WorkLine) -> &str {
    let ended = [&line.result, &line.stopped];
    let ended = ended.into_iter().find(|said| !said.is_empty());
    ended.unwrap_or(&line.label)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Started {
    pub asked: Option<Asked>,
    pub cancels: Option<u32>,
}

// The clipboard keeps one clip: a new copy takes the place of the one still running.
#[derive(Debug, Default)]
pub struct DiscordCopy {
    path: String,
    sharing: Sharing,
    replaced: Vec<Sharing>,
}

impl DiscordCopy {
    // None when this clip is already on its way.
    pub fn start(&mut self, path: &str) -> Option<Started> {
        let wanted = self.sharing.running() && !self.sharing.is_stopping();
        if wanted && self.path == path {
            return None;
        }
        path.clone_into(&mut self.path);
        let mut before = std::mem::replace(&mut self.sharing, Sharing::started(true));
        let mut cancels = None;
        if before.running() {
            cancels = before.cancel();
            self.replaced.push(before);
        }
        Some(Started {
            asked: self.sharing.asked(),
            cancels,
        })
    }

    pub fn shows(&self, job: &CompressJob) -> bool {
        self.sharing.follows(job)
    }

    // True for a copy replaced by another one: its end interests nobody.
    pub fn has_replaced(&self, job: &CompressJob) -> bool {
        self.replaced.iter().any(|copy| copy.follows(job))
    }

    // Gives back a job to cancel, as soon as it has a number.
    pub fn moved(&mut self, job: &CompressJob) -> Option<u32> {
        if self.shows(job) {
            return self.sharing.moved(job);
        }
        let place = self.replaced.iter().position(|copy| copy.follows(job))?;
        let cancels = self.replaced[place].moved(job);
        if !self.replaced[place].running() {
            self.replaced.remove(place);
        }
        cancels
    }

    // True for the copy that the line shows: the others were given up.
    pub fn refused(&mut self, asked: Option<Asked>) -> bool {
        self.replaced.retain(|copy| copy.asked() != asked);
        let shown = self.sharing.asked() == asked;
        if shown {
            self.sharing = Sharing::default();
        }
        shown
    }

    pub fn cancel(&mut self) -> Option<u32> {
        self.sharing.cancel()
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn running(&self) -> bool {
        self.sharing.running()
    }

    pub fn forget(&mut self) {
        if !self.running() {
            self.sharing = Sharing::default();
        }
    }

    pub fn line(&self, language: Language) -> Option<WorkLine> {
        self.sharing.asked()?;
        let name = ("name", file_name(&self.path).into());
        Some(WorkLine {
            label: phrase(language, "sharing.forDiscord", &[name]),
            ..self.sharing.line(language)
        })
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::library::{CompressCodec, CompressPlan};

    use super::*;
    use crate::compress::JobState;

    const ACE: &str = r"C:\Clips\ace.mp4";
    const WIN: &str = r"C:\Clips\win.mp4";

    fn job(id: u32, asked: Option<Asked>, state: JobState) -> CompressJob {
        CompressJob {
            id,
            source: ACE.into(),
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
            asked,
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
    fn a_second_click_on_a_clip_being_copied_starts_nothing() {
        let mut copy = DiscordCopy::default();
        assert_eq!(copy.line(Language::Fr), None);
        let first = copy.start(ACE).expect("started");
        assert!(first.asked.is_some_and(|asked| asked.copies));
        assert_eq!(first.cancels, None);
        assert_eq!(copy.start(ACE), None);
        copy.moved(&job(1, first.asked, done()));
        let again = copy.start(ACE).expect("copied again once it is over");
        assert_eq!(again.cancels, None);
        assert_ne!(again.asked, first.asked);
    }

    #[test]
    fn another_clip_takes_the_place_of_the_copy_that_runs() {
        let mut copy = DiscordCopy::default();
        let first = copy.start(ACE).expect("started").asked;
        copy.moved(&job(1, first, JobState::Queued));
        let second = copy.start(WIN).expect("started");
        assert_eq!(second.cancels, Some(1));
        let ended = job(1, first, JobState::Cancelled);
        assert!(copy.has_replaced(&ended) && !copy.shows(&ended));
        assert_eq!(copy.moved(&ended), None);
        assert!(!copy.has_replaced(&ended), "tried again from the queue");
        let line = copy.line(Language::Fr).expect("the second one");
        assert!(line.running && line.stopped.is_empty());
        assert_eq!(told(&line), "Copie de win.mp4 pour Discord");
    }

    #[test]
    fn a_copy_replaced_before_it_has_a_number_is_cancelled_with_it() {
        let mut copy = DiscordCopy::default();
        let first = copy.start(ACE).expect("started").asked;
        let second = copy.start(WIN).expect("started");
        assert_eq!(second.cancels, None);
        assert_eq!(copy.moved(&job(7, first, JobState::Queued)), Some(7));
        assert_eq!(copy.moved(&job(8, second.asked, JobState::Queued)), None);
    }

    #[test]
    fn a_replaced_copy_that_is_refused_leaves_the_new_one_alone() {
        let mut copy = DiscordCopy::default();
        let first = copy.start(ACE).expect("started").asked;
        let second = copy.start(WIN).expect("started").asked;
        assert!(!copy.refused(first));
        assert!(copy.running());
        assert!(!copy.has_replaced(&job(1, first, JobState::Queued)));
        assert!(copy.refused(second));
        assert_eq!(copy.line(Language::Fr), None);
    }

    #[test]
    fn a_cancelled_copy_can_be_asked_again_before_it_has_stopped() {
        let mut copy = DiscordCopy::default();
        let first = copy.start(ACE).expect("started").asked;
        copy.moved(&job(1, first, JobState::Queued));
        assert_eq!(copy.cancel(), Some(1));
        assert!(copy.start(ACE).is_some());
        let mut copy = DiscordCopy::default();
        let asked = copy.start(ACE).expect("started").asked;
        copy.moved(&job(1, asked, JobState::Cancelled));
        let line = copy.line(Language::Fr).expect("stopped");
        assert_eq!(told(&line), "Compression annulée.");
    }

    #[test]
    fn only_a_copy_that_is_over_is_forgotten() {
        let mut copy = DiscordCopy::default();
        let asked = copy.start(ACE).expect("started").asked;
        copy.forget();
        assert!(copy.running());
        copy.moved(&job(1, asked, done()));
        let line = copy.line(Language::Fr).expect("the result");
        assert_eq!(told(&line), "Compressé et copié : ace_20MB.mp4 (9,3 Mo)");
        copy.forget();
        assert_eq!(copy.line(Language::Fr), None);
    }
}

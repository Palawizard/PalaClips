use palaclips_engine::events::Localized;

use crate::checks::FirstLaunchChecks;
use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::format::read_together;
use crate::view::settings::quality::encoders::{Encoders, Reading};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Pending,
    Passed,
    Trouble,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub state: CheckState,
    pub label: String,
    pub detail: String,
}

impl CheckRow {
    pub fn said(&self, language: Language) -> String {
        read_together(language, &[&self.label, &self.detail])
    }
}

#[derive(Debug)]
pub struct Checks<'a> {
    pub language: Language,
    pub answer: Option<&'a Result<FirstLaunchChecks, Localized>>,
    pub encoders: &'a Encoders,
    pub clips_dir: &'a str,
}

type Verdict = (CheckState, String);

impl Checks<'_> {
    fn say(&self, key: &str, named: &[(&str, &str)]) -> String {
        let named: Vec<_> = named
            .iter()
            .map(|(name, value)| (*name, (*value).into()))
            .collect();
        phrase(self.language, key, &named)
    }

    fn pending(&self) -> Verdict {
        let told = text(self.language, "onboarding.checks.pending");
        (CheckState::Pending, told)
    }

    fn of_the_computer(&self, verdict: impl Fn(&FirstLaunchChecks) -> Verdict) -> Verdict {
        match self.answer {
            None => self.pending(),
            Some(Err(error)) => (CheckState::Trouble, message(self.language, error)),
            Some(Ok(checks)) => verdict(checks),
        }
    }

    fn windows(&self, checks: &FirstLaunchChecks) -> Verdict {
        let Some(build) = checks.windows_build else {
            let told = text(self.language, "onboarding.checks.windowsUnknown");
            return (CheckState::Trouble, told);
        };
        let (state, key) = if checks.windows_supported {
            (CheckState::Passed, "onboarding.checks.windowsOk")
        } else {
            (CheckState::Trouble, "onboarding.checks.windowsOld")
        };
        (state, self.say(key, &[("build", &build.to_string())]))
    }

    fn folder(&self, checks: &FirstLaunchChecks) -> Verdict {
        let (state, key) = match &checks.clips_dir_problem {
            None => (CheckState::Passed, "onboarding.checks.folderOk"),
            // The question about the folder will not be asked.
            Some(_) if self.blocked() => (CheckState::Trouble, "onboarding.checks.folderRefused"),
            Some(_) => (CheckState::Trouble, "onboarding.checks.folderReadOnly"),
        };
        let detail = checks.clips_dir_problem.as_deref().unwrap_or_default();
        let named = [("path", self.clips_dir), ("detail", detail)];
        (state, self.say(key, &named))
    }

    fn encoder(&self) -> Verdict {
        let (state, key, codecs) = match self.encoders.reading(self.language) {
            Reading::Unread => return self.pending(),
            Reading::Unreadable(error) => {
                return (CheckState::Trouble, message(self.language, &error));
            }
            Reading::Nothing => (
                CheckState::Trouble,
                "onboarding.checks.encoderMissing",
                String::new(),
            ),
            Reading::Processor(codecs) => {
                (CheckState::Trouble, "onboarding.checks.encoderCpu", codecs)
            }
            Reading::Graphics(codecs) => {
                (CheckState::Passed, "onboarding.checks.encoderOk", codecs)
            }
        };
        (state, self.say(key, &[("codecs", &codecs)]))
    }

    pub fn rows(&self) -> [CheckRow; 3] {
        let row = |key, (state, detail)| CheckRow {
            state,
            label: text(self.language, key),
            detail,
        };
        [
            row(
                "onboarding.checks.windows",
                self.of_the_computer(|checks| self.windows(checks)),
            ),
            row("onboarding.checks.encoder", self.encoder()),
            row(
                "onboarding.checks.folder",
                self.of_the_computer(|checks| self.folder(checks)),
            ),
        ]
    }

    // None while something is still being checked.
    pub fn trouble(&self) -> Option<bool> {
        let states = self.rows().map(|row| row.state);
        (!states.contains(&CheckState::Pending)).then(|| states.contains(&CheckState::Trouble))
    }

    // The assistant can go no further: nothing on this computer makes a video.
    pub fn blocked(&self) -> bool {
        self.encoders.reading(self.language) == Reading::Nothing
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::VideoCodec;
    use palaclips_engine::encode::EncoderInfo;

    use super::*;

    fn computer(build: Option<u32>, supported: bool, folder: Option<&str>) -> FirstLaunchChecks {
        FirstLaunchChecks {
            windows_build: build,
            windows_supported: supported,
            clips_dir_problem: folder.map(str::to_owned),
        }
    }

    fn read(list: &[(VideoCodec, bool, bool)]) -> Encoders {
        let mut encoders = Encoders::default();
        let list = list.iter().map(|(codec, hardware, works)| EncoderInfo {
            adapter: None,
            name: String::new(),
            description: String::new(),
            codec: *codec,
            hardware: *hardware,
            failure: (!works).then(|| "refused".into()),
        });
        encoders.answered(Ok(list.collect()));
        encoders
    }

    fn with_graphics() -> Encoders {
        read(&[
            (VideoCodec::Hevc, true, true),
            (VideoCodec::H264, true, true),
            (VideoCodec::Av1, true, false),
            (VideoCodec::H264, false, true),
        ])
    }

    fn checks<'a>(
        answer: Option<&'a Result<FirstLaunchChecks, Localized>>,
        encoders: &'a Encoders,
    ) -> Checks<'a> {
        Checks {
            language: Language::En,
            answer,
            encoders,
            clips_dir: r"D:\Clips",
        }
    }

    #[test]
    fn nothing_is_concluded_before_every_answer() {
        let (healthy, unread) = (Ok(computer(Some(26100), true, None)), Encoders::default());
        let encoders = with_graphics();
        assert_eq!(checks(None, &encoders).trouble(), None);
        let half = checks(Some(&healthy), &unread);
        assert_eq!(half.trouble(), None);
        assert_eq!(half.rows()[1].state, CheckState::Pending);
        assert!(!half.blocked());
        assert_eq!(checks(Some(&healthy), &encoders).trouble(), Some(false));
    }

    #[test]
    fn encoders_that_could_not_be_read_are_not_said_to_be_missing() {
        let healthy = Ok(computer(Some(26100), true, None));
        let mut encoders = Encoders::default();
        encoders.answered(Err(Localized::new("internal_error")));
        let checks = checks(Some(&healthy), &encoders);
        let row = &checks.rows()[1];
        assert_eq!(row.state, CheckState::Trouble);
        let told = message(Language::En, &Localized::new("internal_error"));
        assert_eq!(row.detail, told);
        assert_eq!(checks.trouble(), Some(true));
        assert!(!checks.blocked());
    }

    #[test]
    fn a_computer_where_nothing_encodes_is_blocked() {
        let healthy = Ok(computer(Some(26100), true, None));
        for (list, blocked) in [
            (&[][..], true),
            (&[(VideoCodec::H264, true, false)][..], true),
            (&[(VideoCodec::H264, false, true)][..], false),
        ] {
            let encoders = read(list);
            let checks = checks(Some(&healthy), &encoders);
            assert_eq!(checks.trouble(), Some(true));
            assert_eq!(checks.blocked(), blocked);
            let locked = Ok(computer(Some(26100), true, Some("denied")));
            let told = &super::tests::checks(Some(&locked), &encoders).rows()[2].detail;
            assert!(told.contains("denied"), "{told}");
            let another = told.contains("Pick another folder");
            assert_eq!(another, !blocked, "the question comes only later: {told}");
        }
    }

    #[test]
    fn the_codecs_are_named_once_each_and_only_the_working_ones() {
        let healthy = Ok(computer(Some(26100), true, None));
        let encoders = with_graphics();
        let rows = checks(Some(&healthy), &encoders).rows();
        assert!(rows[1].detail.starts_with("H.264 · HEVC"), "{rows:?}");
        assert!(!rows[1].detail.contains("AV1"));
        assert_eq!(rows[0].detail, "Build 26100");
        assert_eq!(rows[2].detail, r"D:\Clips");
    }

    #[test]
    fn an_old_windows_an_unknown_one_and_a_locked_folder_are_troubles() {
        let encoders = with_graphics();
        for (answer, row, expected) in [
            (computer(Some(19045), false, None), 0, "19045"),
            (computer(None, true, None), 0, "Windows"),
            (computer(Some(26100), true, Some("denied")), 2, "denied"),
        ] {
            let answer = Ok(answer);
            let checks = checks(Some(&answer), &encoders);
            let shown = &checks.rows()[row];
            assert_eq!(shown.state, CheckState::Trouble, "{shown:?}");
            assert!(shown.detail.contains(expected), "{shown:?}");
            assert_eq!(checks.trouble(), Some(true));
        }
    }

    #[test]
    fn failed_checks_say_why_on_their_rows_only() {
        let (failed, encoders) = (Err(Localized::new("internal_error")), with_graphics());
        let rows = checks(Some(&failed), &encoders).rows();
        let states = rows.map(|row| row.state);
        let (trouble, passed) = (CheckState::Trouble, CheckState::Passed);
        assert_eq!(states, [trouble, passed, trouble]);
    }
}

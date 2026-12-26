use std::collections::HashSet;
use std::time::Duration;

use palaclips_engine::events::Localized;

use crate::i18n::{Language, phrase, render, text};
use crate::status::ActiveAlert;
use crate::view::destination::{Destination, Section, View};

pub fn fixed_in(code: &str) -> Option<Destination> {
    let destination = match code {
        "capture_fallback_monitor"
        | "captured_window_closed"
        | "window_missing"
        | "monitor_missing"
        | "primary_monitor_missing" => Destination::page(View::Capture),
        "app_track_silent"
        | "audio_device_unavailable"
        | "no_audio_device"
        | "device_in_exclusive_use" => Destination::page(View::Audio),
        "cpu_encoder_overloaded"
        | "replay_folder_unavailable"
        | "capture_gpu_saturated"
        | "no_hardware_encoder"
        | "codec_unavailable" => Destination::settings(Section::Replay),
        "hotkey_unavailable" | "hotkeys_taken" | "hotkeys_invalid" => {
            Destination::settings(Section::Hotkeys)
        }
        "update_available" => Destination::settings(Section::General),
        _ => return None,
    };
    Some(destination)
}

pub fn fix_label(language: Language, code: &str) -> Option<String> {
    let page = text(language, fixed_in(code)?.name_key());
    Some(phrase(language, "alerts.open", &[("page", page.into())]))
}

#[derive(Debug, Default)]
pub struct Dismissed(HashSet<u64>);

impl Dismissed {
    pub fn dismiss(&mut self, alert: &ActiveAlert) {
        self.0.insert(alert.raised);
    }

    pub fn forget_gone(&mut self, alerts: &[ActiveAlert]) {
        self.0
            .retain(|raised| alerts.iter().any(|alert| alert.raised == *raised));
    }

    pub fn visible<'a>(&mut self, alerts: &'a [ActiveAlert]) -> Vec<&'a ActiveAlert> {
        self.forget_gone(alerts);
        alerts
            .iter()
            .filter(|alert| !self.0.contains(&alert.raised))
            .collect()
    }
}

pub const NOTICE: Duration = Duration::from_secs(6);

pub fn message(language: Language, message: &Localized) -> String {
    let mut rendered = render(language, message);
    if language != Language::ZhCn {
        return sentence(&rendered);
    }
    if !rendered.is_empty() && !rendered.ends_with(['。', '！', '？', '…', '.', '!', '?']) {
        rendered.push('。');
    }
    rendered
}

// Some messages are written to follow a colon in another one.
pub fn sentence(message: &str) -> String {
    let mut letters = message.chars();
    let Some(first) = letters.next() else {
        return String::new();
    };
    let stop = if message.ends_with(['.', '!', '?', '…']) {
        ""
    } else {
        "."
    };
    format!("{}{}{stop}", first.to_uppercase(), letters.as_str())
}

pub fn focus_after_removal(removed: usize, left: usize) -> Option<usize> {
    left.checked_sub(1).map(|last| removed.min(last))
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::{Localized, Severity};

    use super::*;
    use crate::actions::about_clips;
    use crate::i18n::{Language, text};
    use crate::status::AppStatus;

    fn raise(status: &mut AppStatus, text: Localized) {
        status.apply(&crate::status::alert(Severity::Warning, text));
    }

    fn codes(visible: &[&ActiveAlert]) -> Vec<&'static str> {
        visible.iter().map(|alert| alert.text.code).collect()
    }

    #[test]
    fn chinese_alerts_end_in_one_full_stop_and_preserve_file_names() {
        let language = Language::ZhCn;
        let full = Localized::new("disk_full");
        assert_eq!(message(language, &full), "存放片段的磁盘已满。");
        let missing = Localized::new("file_missing");
        let failed = about_clips(&["demo。{clip}.mp4".into()], &missing);
        assert_eq!(
            message(language, &failed),
            "无法处理“demo。{clip}.mp4”。文件已被删除或移动。"
        );
    }

    #[test]
    fn an_alert_leads_to_the_page_that_fixes_it() {
        assert_eq!(
            fixed_in("window_missing"),
            Some(Destination::page(View::Capture))
        );
        for code in ["hotkeys_taken", "hotkeys_invalid"] {
            let hotkeys = Destination::settings(Section::Hotkeys);
            assert_eq!(fixed_in(code), Some(hotkeys), "{code}");
        }
        assert_eq!(fixed_in("recording_failed"), None);
        let label = |code| fix_label(Language::Fr, code);
        assert_eq!(label("window_missing").as_deref(), Some("Ouvrir Capture"));
        assert_eq!(label("recording_failed"), None);
    }

    #[test]
    fn every_page_an_alert_opens_has_a_name_in_every_language() {
        for code in ["window_missing", "no_audio_device", "update_available"] {
            let key = fixed_in(code).expect("page").name_key();
            for language in Language::ALL {
                assert_ne!(text(language, key), key);
            }
        }
    }

    #[test]
    fn a_dismissed_alert_stays_away_until_its_problem_is_met_again() {
        let mut status = AppStatus::default();
        let mut dismissed = Dismissed::default();
        let silent = || Localized::new("app_track_silent").with("app", "Discord");
        raise(&mut status, silent());
        raise(&mut status, Localized::new("disk_almost_full"));
        dismissed.dismiss(&status.alerts[0]);
        let left = codes(&dismissed.visible(&status.alerts));
        assert_eq!(left, ["disk_almost_full"]);
        raise(&mut status, silent());
        let back = codes(&dismissed.visible(&status.alerts));
        assert_eq!(back, ["disk_almost_full", "app_track_silent"]);
    }

    #[test]
    fn the_alert_of_another_clip_stays_when_one_is_dismissed() {
        let mut status = AppStatus::default();
        let mut dismissed = Dismissed::default();
        for clip in ["one.mp4", "two.mp4"] {
            let failed = about_clips(&[clip.into()], &Localized::new("disk_full"));
            raise(&mut status, failed);
        }
        dismissed.dismiss(&status.alerts[0]);
        let left = dismissed.visible(&status.alerts);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].text.params["clip"], "two.mp4");
        assert_ne!(status.alerts[0].key(), status.alerts[1].key());
    }

    #[test]
    fn the_focus_goes_to_the_next_alert_then_to_the_last_one() {
        assert_eq!(focus_after_removal(0, 2), Some(0));
        assert_eq!(focus_after_removal(2, 2), Some(1));
        assert_eq!(focus_after_removal(0, 0), None);
    }

    #[test]
    fn a_message_shown_alone_reads_as_a_sentence() {
        for (message, shown) in [
            ("", ""),
            ("écran introuvable", "Écran introuvable."),
            ("Le disque est plein.", "Le disque est plein."),
            ("Reconnecter ?", "Reconnecter ?"),
        ] {
            assert_eq!(sentence(message), shown);
        }
    }
}

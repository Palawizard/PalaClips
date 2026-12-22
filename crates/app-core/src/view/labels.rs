pub fn recording_title_key(running: bool) -> &'static str {
    if running {
        "status.recordingRunning"
    } else {
        "status.recordingStopped"
    }
}

pub fn recording_action_key(running: bool) -> &'static str {
    if running {
        "status.stop"
    } else {
        "status.start"
    }
}

pub fn clip_hint_key(plays_on_click: bool) -> &'static str {
    if plays_on_click {
        "clips.playHint"
    } else {
        "clips.openHint"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, text};

    #[test]
    fn the_recording_button_says_what_a_press_does() {
        assert_eq!(text(Language::Fr, recording_action_key(false)), "Démarrer");
        assert_eq!(text(Language::Fr, recording_action_key(true)), "Arrêter");
    }

    #[test]
    fn the_title_of_a_recording_says_whether_it_runs() {
        let title = |running| text(Language::Fr, recording_title_key(running));
        assert_eq!(title(true), "Enregistrement en cours");
        assert_eq!(title(false), "Enregistrement arrêté");
    }

    #[test]
    fn a_recent_clip_says_whether_a_click_plays_or_opens_it() {
        assert_ne!(
            text(Language::Fr, clip_hint_key(true)),
            text(Language::Fr, clip_hint_key(false))
        );
        assert_eq!(clip_hint_key(true), "clips.playHint");
    }
}

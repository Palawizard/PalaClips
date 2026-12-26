use crate::view::destination::{Destination, Section, View};

// Where every setting restarts the armed replay, the title says it once for all of them.
pub fn title_key(place: &Destination) -> &'static str {
    match (place.view, place.section) {
        (View::Capture, _) | (View::Settings, Some(Section::Games)) => "settings.allRestart",
        (View::Audio, _) => "settings.allButNamesRestart",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::EngineConfig;
    use palaclips_engine::engine::needs_restart;

    use super::*;

    type Change = fn(&mut EngineConfig);

    #[test]
    fn a_title_speaks_of_a_restart_only_where_the_engine_asks_for_one() {
        let capture = Destination::page(View::Capture);
        let audio = Destination::page(View::Audio);
        let changes: [(Destination, Change); 6] = [
            (capture.clone(), |config| {
                config.video.capture_cursor ^= true
            }),
            (capture, |config| config.video.draw_border ^= true),
            (audio, |config| config.audio.record_full_mix ^= true),
            (Destination::settings(Section::Games), |config| {
                config.games.always.push("game.exe".into());
            }),
            (Destination::settings(Section::Storage), |config| {
                config.storage.quota_gb = Some(500);
            }),
            (Destination::settings(Section::Storage), |config| {
                config.storage.clips_dir = Some("D:\\Clips".into());
            }),
        ];
        let before = EngineConfig::default();
        for (place, change) in changes {
            let mut after = before.clone();
            change(&mut after);
            let restarts = needs_restart(&before, &after);
            assert_eq!(!title_key(&place).is_empty(), restarts, "{place:?}");
        }
        for section in [Section::Hotkeys, Section::Playback, Section::General] {
            assert_eq!(title_key(&Destination::settings(section)), "");
        }
        let marked_one_by_one = Destination::settings(Section::Replay);
        assert_eq!(title_key(&marked_one_by_one), "");
    }
}

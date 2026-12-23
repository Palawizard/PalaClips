use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::TrackKind;

use crate::i18n::{Language, text};
use crate::settings::default_names;
use crate::status::TrackInfo;

pub const APP_COLORS: u32 = 11;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackColor {
    Mix,
    Microphone,
    Game,
    Application(u32),
}

pub fn kind_of_title(title: &str, audio: Option<&AudioSettings>) -> TrackKind {
    audio
        .and_then(|audio| {
            named(
                title,
                [
                    audio.full_mix_label.as_deref(),
                    audio.microphone_label.as_deref(),
                    audio.game_label.as_deref(),
                ],
            )
        })
        .or_else(|| {
            Language::ALL.map(default_names).iter().find_map(|names| {
                named(
                    title,
                    [&names.mix, &names.microphone, &names.game].map(|name| Some(&**name)),
                )
            })
        })
        .unwrap_or(TrackKind::Application)
}

fn named(title: &str, [mix, microphone, game]: [Option<&str>; 3]) -> Option<TrackKind> {
    [
        (mix, TrackKind::Mix),
        (microphone, TrackKind::Microphone),
        (game, TrackKind::Game),
    ]
    .into_iter()
    .find_map(|(name, kind)| (name == Some(title)).then_some(kind))
}

pub fn app_order(audio: &AudioSettings) -> Vec<String> {
    audio
        .app_tracks
        .iter()
        .filter(|track| track.enabled)
        .map(|track| track.label.clone())
        .collect()
}

// Settings that wait for the next start do not recolor what is being captured.
pub fn running_order(tracks: &[TrackInfo]) -> Vec<String> {
    let apps = tracks.iter();
    let apps = apps.filter(|track| track.kind == TrackKind::Application);
    apps.map(|track| track.title.clone()).collect()
}

// What a screen reader says of a line, whose peak moves on its own.
pub fn track_line(language: Language, name: &str, peak: &str, state: &str, source: &str) -> String {
    let peak = format!("{} {peak}", text(language, "roster.peak"));
    let parts = [name, &peak, state, source];
    let said: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    said.join(", ")
}

pub fn chosen_name(name: &str, default_name: &str) -> Option<String> {
    (name != default_name).then(|| name.to_owned())
}

pub fn track_color(kind: TrackKind, title: &str, app_order: &[String]) -> TrackColor {
    match kind {
        TrackKind::Mix => TrackColor::Mix,
        TrackKind::Microphone => TrackColor::Microphone,
        TrackKind::Game => TrackColor::Game,
        TrackKind::Application => {
            let place = app_order.iter().position(|app| app == title);
            let slot = place.map_or_else(|| hash(title), |place| place as u32);
            TrackColor::Application(slot % APP_COLORS)
        }
    }
}

fn hash(text: &str) -> u32 {
    let mut units = [0; 2];
    text.chars().fold(0_u32, |value, char| {
        let first = char.encode_utf16(&mut units)[0];
        value.wrapping_mul(31).wrapping_add(u32::from(first))
    })
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::AppTrack;
    use palaclips_engine::events::TrackDescriptor;

    use super::*;

    const SLOTS_OF_THE_WEB_INTERFACE: [(&str, u32); 4] = [
        ("Discord", 1),
        ("Spotify", 7),
        ("Mozilla Firefox", 10),
        ("Écoute \u{1F3A7} zoé", 4),
    ];

    #[test]
    fn a_line_reads_its_name_its_peak_its_state_and_its_source() {
        let line = |source| track_line(Language::Fr, "2 Micro", "\u{2212}12 dB", "Capture", source);
        assert_eq!(line(""), "2 Micro, Crête \u{2212}12 dB, Capture");
        assert_eq!(
            line("Casque"),
            "2 Micro, Crête \u{2212}12 dB, Capture, Casque"
        );
    }

    #[test]
    fn the_running_tracks_keep_their_colors_when_the_settings_change() {
        let track = |kind, title: &str| {
            TrackInfo::named(TrackDescriptor {
                title: title.into(),
                kind,
            })
        };
        let running = running_order(&[
            track(TrackKind::Mix, "Mix"),
            track(TrackKind::Application, "Discord"),
            track(TrackKind::Application, "Spotify"),
        ]);
        assert_eq!(running, ["Discord", "Spotify"]);
        let color = track_color(TrackKind::Application, "Spotify", &running);
        assert_eq!(color, TrackColor::Application(1));
    }

    #[test]
    fn only_the_tracks_that_are_on_take_a_color() {
        let track = |label: &str, enabled| AppTrack {
            exe_name: format!("{label}.exe"),
            label: label.into(),
            enabled,
            sync_offset_ms: 0,
        };
        let audio = AudioSettings {
            app_tracks: vec![
                track("Discord", true),
                track("Spotify", false),
                track("Firefox", true),
            ],
            ..AudioSettings::default()
        };
        assert_eq!(app_order(&audio), ["Discord", "Firefox"]);
    }

    #[test]
    fn a_track_is_known_by_its_name_in_every_language() {
        for (title, kind) in [
            ("Mix complet", TrackKind::Mix),
            ("Full mix", TrackKind::Mix),
            ("Mezcla completa", TrackKind::Mix),
            ("Micro", TrackKind::Microphone),
            ("Mic", TrackKind::Microphone),
            ("Jeu", TrackKind::Game),
            ("Game", TrackKind::Game),
            ("Juego", TrackKind::Game),
            ("Discord", TrackKind::Application),
        ] {
            assert_eq!(kind_of_title(title, None), kind, "{title}");
        }
    }

    #[test]
    fn a_chosen_name_wins_over_the_default_ones() {
        let audio = AudioSettings {
            full_mix_label: Some("Jeu".into()),
            game_label: Some("Partie".into()),
            ..AudioSettings::default()
        };
        assert_eq!(kind_of_title("Jeu", Some(&audio)), TrackKind::Mix);
        assert_eq!(kind_of_title("Partie", Some(&audio)), TrackKind::Game);
        assert_eq!(kind_of_title("Micro", Some(&audio)), TrackKind::Microphone);
    }

    #[test]
    fn a_name_equal_to_the_default_is_not_a_choice() {
        assert_eq!(chosen_name("Micro", "Micro"), None);
        assert_eq!(chosen_name("Voix", "Micro"), Some("Voix".into()));
    }

    #[test]
    fn an_app_keeps_its_color_by_place_then_by_name() {
        let order: Vec<String> = (0..12).map(|index| format!("app{index}")).collect();
        let color = |title: &str| track_color(TrackKind::Application, title, &order);
        assert_eq!(color("app1"), TrackColor::Application(1));
        assert_eq!(color("app11"), TrackColor::Application(0));
        for (title, slot) in SLOTS_OF_THE_WEB_INTERFACE {
            assert_eq!(color(title), TrackColor::Application(slot), "{title}");
        }
        assert_eq!(track_color(TrackKind::Mix, "app1", &order), TrackColor::Mix);
    }
}

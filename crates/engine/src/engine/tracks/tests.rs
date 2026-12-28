use super::*;
use crate::config::{AppTrack, GameSettings};
use crate::foreground::ForegroundWindow;

#[test]
fn the_game_track_follows_the_sorted_apps() {
    let config = EngineConfig {
        games: GameSettings {
            always: vec!["DeltaForceClient-Win64-Shipping.exe".into()],
            ignored: vec!["Tools3000.exe".into()],
        },
        ..EngineConfig::default()
    };
    let mut game = audio_sources(&config)
        .into_iter()
        .find_map(|(source, ..)| match source {
            AudioSource::Game(game) => Some(game),
            _ => None,
        })
        .expect("game track");
    let window = |exe_name: &str, has_caption| ForegroundWindow {
        pid: 4242,
        exe_name: exe_name.into(),
        covers_monitor: true,
        has_caption,
        overlay: false,
        steam_game: false,
    };
    assert!(!game.on_foreground(&window("Tools3000.exe", false), |_| true));
    assert!(
        game.on_foreground(&window("DeltaForceClient-Win64-Shipping.exe", true), |_| {
            true
        })
    );
}

#[test]
fn tracks_follow_the_mix_mic_apps_game_order() {
    let mut config = EngineConfig::default();
    config.audio.app_tracks = vec![
        AppTrack {
            exe_name: "Discord.exe".into(),
            label: "Discord".into(),
            enabled: true,
            sync_offset_ms: 0,
        },
        AppTrack {
            exe_name: "chrome.exe".into(),
            label: "Navigateur".into(),
            enabled: false,
            sync_offset_ms: 0,
        },
    ];
    config.audio.desktop_in_full_mix = true;
    config.audio.full_mix_sync_offset_ms = -120;
    let titles: Vec<(String, i32)> = audio_sources(&config)
        .into_iter()
        .map(|(_, title, offset)| (title, offset))
        .collect();
    assert_eq!(
        titles,
        [
            ("Mix complet".to_owned(), -120),
            ("Micro".to_owned(), 0),
            ("Discord".to_owned(), 0),
            ("Jeu".to_owned(), 0),
        ]
    );
}

fn plan(config: &EngineConfig) -> Vec<&'static str> {
    mixdowns(&config.audio, &audio_sources(config))
        .iter()
        .map(|mixdown| match mixdown {
            Mixdown::None => "seule",
            Mixdown::Feed { .. } => "dans la piste 1",
            Mixdown::Mix { buses, .. } if buses.len() == 2 => "somme de 2",
            Mixdown::Mix { .. } => "somme",
        })
        .collect()
}

#[test]
fn the_full_mix_waits_for_the_latest_track_it_adds() {
    let mut config = EngineConfig::default();
    config.audio.microphone_sync_offset_ms = -450;
    config.audio.game_sync_offset_ms = 80;
    let plan = mixdowns(&config.audio, &audio_sources(&config));
    assert!(matches!(plan[0], Mixdown::Mix { lag_ms: 600, .. }));
    config.audio.microphone_in_full_mix = false;
    let plan = mixdowns(&config.audio, &audio_sources(&config));
    assert!(matches!(plan[0], Mixdown::Mix { lag_ms: 200, .. }));
}

#[test]
fn a_game_also_chosen_as_an_app_track_is_added_once() {
    let mut config = EngineConfig::default();
    config.audio.game_exe = Some("FortniteClient-Win64-Shipping.exe".into());
    config.audio.app_tracks = vec![AppTrack {
        exe_name: "fortniteclient-win64-shipping.exe".into(),
        label: "Fortnite".into(),
        enabled: true,
        sync_offset_ms: 0,
    }];
    let sources = audio_sources(&config);
    let plan = mixdowns(&config.audio, &sources);
    let Mixdown::Feed { duplicates, .. } = &plan[3] else {
        panic!("la piste Jeu doit alimenter la piste 1");
    };
    assert!(sources[3].0.is_one_of(duplicates));
    let Mixdown::Feed { duplicates, .. } = &plan[2] else {
        panic!("la piste d'appli doit alimenter la piste 1");
    };
    assert!(!sources[2].0.is_one_of(duplicates));
    config.audio.game_exe = Some("Discord.exe".into());
    let sources = audio_sources(&config);
    let Mixdown::Feed { duplicates, .. } = &mixdowns(&config.audio, &sources)[3] else {
        panic!("la piste Jeu doit alimenter la piste 1");
    };
    assert!(!sources[3].0.is_one_of(duplicates));
}

#[test]
fn the_full_mix_adds_up_the_chosen_tracks_unless_it_takes_the_desktop() {
    let mut config = EngineConfig::default();
    assert!(matches!(
        audio_sources(&config)[0].0,
        AudioSource::TracksMix
    ));
    assert_eq!(
        plan(&config),
        ["somme de 2", "dans la piste 1", "dans la piste 1"]
    );
    config.audio.desktop_in_full_mix = true;
    assert!(matches!(
        audio_sources(&config)[0].0,
        AudioSource::DesktopExceptPalaClips
    ));
    assert_eq!(plan(&config), ["somme", "dans la piste 1", "seule"]);
    config.audio.desktop_excludes_palaclips = false;
    assert!(matches!(
        audio_sources(&config)[0].0,
        AudioSource::SystemMix { .. }
    ));
    assert_eq!(plan(&config), ["somme", "dans la piste 1", "seule"]);
    config.audio.microphone_in_full_mix = false;
    assert_eq!(plan(&config), ["seule", "seule", "seule"]);
}

#[test]
fn renamed_tracks_keep_their_order_and_offsets() {
    let mut config = EngineConfig::default();
    config.audio.full_mix_label = Some("Tout".into());
    config.audio.microphone_label = Some("Voix".into());
    config.audio.game_label = Some("Partie".into());
    config.audio.game_sync_offset_ms = 40;
    let titles: Vec<(String, i32)> = audio_sources(&config)
        .into_iter()
        .map(|(_, title, offset)| (title, offset))
        .collect();
    assert_eq!(
        titles,
        [
            ("Tout".to_owned(), 0),
            ("Voix".to_owned(), 0),
            ("Partie".to_owned(), 40),
        ]
    );
}

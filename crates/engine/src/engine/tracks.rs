use crate::audio::{AudioSource, MixBus, Mixdown, mix_lag_ms};
use crate::config::{AudioSettings, EngineConfig};
use crate::events::{TrackDescriptor, TrackKind};
use crate::foreground::CurrentGame;
use crate::mux::MuxStream;

pub fn audio_sources(config: &EngineConfig) -> Vec<(AudioSource, String, i32)> {
    let audio = &config.audio;
    let mut sources = Vec::new();
    if audio.record_full_mix && audio.desktop_in_full_mix {
        sources.push((
            if audio.desktop_excludes_palaclips {
                AudioSource::DesktopExceptPalaClips
            } else {
                AudioSource::SystemMix {
                    device_id: audio.output_device_id.clone(),
                }
            },
            audio.full_mix_title().to_owned(),
            audio.full_mix_sync_offset_ms,
        ));
    } else if audio.record_full_mix {
        sources.push((AudioSource::TracksMix, audio.full_mix_title().to_owned(), 0));
    }
    if audio.record_microphone {
        sources.push((
            AudioSource::Microphone {
                device_id: audio.microphone_device_id.clone(),
                gain_db: audio.microphone_gain_db,
            },
            audio.microphone_title().to_owned(),
            audio.microphone_sync_offset_ms,
        ));
    }
    for track in audio.app_tracks.iter().filter(|track| track.enabled) {
        sources.push((
            AudioSource::Application {
                exe_name: track.exe_name.clone(),
            },
            track.label.clone(),
            track.sync_offset_ms,
        ));
    }
    if audio.auto_game_track {
        sources.push((
            AudioSource::Game(current_game(config)),
            audio.game_title().to_owned(),
            audio.game_sync_offset_ms,
        ));
    }
    sources
}

pub fn mixdowns(audio: &AudioSettings, sources: &[(AudioSource, String, i32)]) -> Vec<Mixdown> {
    let desktop = sources.iter().any(|(source, ..)| {
        matches!(
            source,
            AudioSource::SystemMix { .. } | AudioSource::DesktopExceptPalaClips
        )
    });
    let feeds = |source: &AudioSource| match source.kind() {
        TrackKind::Microphone => audio.microphone_in_full_mix,
        TrackKind::Application | TrackKind::Game => !desktop,
        TrackKind::Mix => false,
    };
    let fed_apps: Vec<String> = sources
        .iter()
        .filter_map(|(source, ..)| match source {
            AudioSource::Application { exe_name } if feeds(source) => Some(exe_name.clone()),
            _ => None,
        })
        .collect();
    let buses: Vec<Option<MixBus>> = sources
        .iter()
        .map(|(source, ..)| feeds(source).then(MixBus::default))
        .collect();
    let mix: Vec<MixBus> = buses.iter().flatten().cloned().collect();
    let lag_ms = mix_lag_ms(
        sources
            .iter()
            .zip(&buses)
            .filter(|(_, bus)| bus.is_some())
            .map(|((.., offset_ms), _)| *offset_ms),
    );
    sources
        .iter()
        .zip(buses)
        .map(|((source, ..), bus)| match (source.kind(), bus) {
            (TrackKind::Game, Some(bus)) => Mixdown::Feed {
                bus,
                duplicates: fed_apps.clone(),
            },
            (_, Some(bus)) => Mixdown::Feed {
                bus,
                duplicates: Vec::new(),
            },
            (TrackKind::Mix, None) if !mix.is_empty() => Mixdown::Mix {
                buses: mix.clone(),
                lag_ms,
            },
            _ => Mixdown::None,
        })
        .collect()
}

pub fn track_descriptors(config: &EngineConfig) -> Vec<TrackDescriptor> {
    audio_sources(config)
        .into_iter()
        .map(|(source, title, _)| TrackDescriptor {
            kind: source.kind(),
            title,
        })
        .collect()
}

pub(super) fn current_game(config: &EngineConfig) -> CurrentGame {
    CurrentGame::new(config.audio.game_exe.clone(), &config.capture)
        .with_lists(config.games.clone())
}

pub(super) fn titled(specs: &[MuxStream], config: &EngineConfig) -> Vec<MuxStream> {
    let titles = track_descriptors(config);
    let mut specs = specs.to_vec();
    if titles.len() + 1 == specs.len() {
        for (spec, track) in specs.iter_mut().skip(1).zip(titles) {
            spec.title = Some(track.title);
        }
    }
    specs
}

#[cfg(test)]
mod tests;

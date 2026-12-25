use palaclips_engine::events::TrackKind;
use palaclips_engine::library::AudioSelection;

use crate::clips::{ClipMix, TrackMix};
use crate::settings::Opening;

pub const FULL_VOLUME: TrackMix = TrackMix {
    volume: 1.0,
    mute: false,
    solo: false,
};

pub fn opening_mix(count: usize, stored: Option<ClipMix>) -> ClipMix {
    stored
        .filter(|stored| stored.tracks.len() == count)
        .unwrap_or_else(|| ClipMix {
            tracks: vec![FULL_VOLUME; count],
            full_mix_chosen: false,
        })
}

fn applied(kinds: &[TrackKind], state: &ClipMix, opening: Opening) -> Opening {
    if state.full_mix_chosen || !kinds.contains(&TrackKind::Mix) {
        return Opening::Everything;
    }
    // The full mix would bring back a track that someone muted or lowered.
    let untouched = kinds
        .iter()
        .zip(&state.tracks)
        .all(|(kind, track)| *kind == TrackKind::Mix || *track == FULL_VOLUME);
    let separate = kinds
        .iter()
        .any(|kind| matches!(kind, TrackKind::Application | TrackKind::Game));
    match opening {
        Opening::FullMix if untouched && kinds.len() > 1 => Opening::FullMix,
        Opening::FullMix | Opening::Separate if separate => Opening::Separate,
        _ => Opening::Everything,
    }
}

pub fn heard_mix(kinds: &[TrackKind], state: &ClipMix, opening: Opening) -> Vec<TrackMix> {
    let applied = applied(kinds, state, opening);
    let heard = |(index, track): (usize, &TrackMix)| {
        let full_mix = kinds.get(index) == Some(&TrackKind::Mix);
        TrackMix {
            mute: track.mute || (full_mix && applied == Opening::Separate && !track.solo),
            solo: track.solo || (full_mix && applied == Opening::FullMix),
            ..*track
        }
    };
    state.tracks.iter().enumerate().map(heard).collect()
}

pub fn change_track(
    kinds: &[TrackKind],
    state: &mut ClipMix,
    opening: Opening,
    index: usize,
    next: TrackMix,
) {
    let heard = heard_mix(kinds, state, opening);
    let (Some(heard), Some(current)) = (heard.get(index), state.tracks.get_mut(index)) else {
        return;
    };
    if kinds.get(index) != Some(&TrackKind::Mix) {
        *current = next;
        return;
    }
    // What only the setting decided is not written with the clip.
    let mute_chosen = next.mute != heard.mute;
    let solo_chosen = next.solo != heard.solo;
    *current = TrackMix {
        mute: if mute_chosen { next.mute } else { current.mute },
        solo: if solo_chosen { next.solo } else { current.solo },
        ..next
    };
    let released = solo_chosen && !next.solo;
    let taken_back = released && applied(kinds, state, opening) == Opening::FullMix;
    state.full_mix_chosen |= mute_chosen || taken_back;
}

pub fn audible_tracks(mix: &[TrackMix]) -> Vec<bool> {
    let solo = mix.iter().any(|track| track.solo);
    mix.iter()
        .map(|track| !track.mute && track.volume > 0.0 && (!solo || track.solo))
        .collect()
}

// How loud every clip is played: what leaves the player does not follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loudness {
    pub percent: u8,
    pub muted: bool,
}

impl Loudness {
    pub fn kept(percent: u8) -> Self {
        Self {
            percent: percent.min(100),
            muted: false,
        }
    }

    // Someone who picks a volume wants to hear it.
    pub fn at(percent: f32) -> Self {
        Self::kept(percent.round().clamp(0.0, 100.0) as u8)
    }

    pub fn moved(self, by: f32) -> Self {
        Self::at(f32::from(self.percent) + by)
    }

    pub fn turned(self) -> Self {
        Self {
            muted: !self.muted,
            ..self
        }
    }

    pub fn is_silent(self) -> bool {
        self.muted || self.percent == 0
    }

    pub fn mute_key(self) -> &'static str {
        if self.muted {
            "player.unmuteAll"
        } else {
            "player.muteAll"
        }
    }

    fn gain(self) -> f32 {
        if self.muted {
            0.0
        } else {
            f32::from(self.percent) / 100.0
        }
    }
}

pub fn player_gains(mix: &[TrackMix], loudness: Loudness) -> Vec<f32> {
    let gain = |(audible, track): (bool, &TrackMix)| {
        if audible {
            track.volume * loudness.gain()
        } else {
            0.0
        }
    };
    audible_tracks(mix).into_iter().zip(mix).map(gain).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompressMix {
    pub single: AudioSelection,
    pub all: AudioSelection,
}

fn selection(mix: &[TrackMix]) -> AudioSelection {
    let (tracks, gains) = audible_tracks(mix)
        .into_iter()
        .zip(mix)
        .enumerate()
        .filter_map(|(index, (audible, track))| audible.then_some((index, track.volume)))
        .unzip();
    AudioSelection { tracks, gains }
}

pub fn compress_mix(kinds: &[TrackKind], state: &ClipMix, opening: Opening) -> Option<CompressMix> {
    let untouched = state.tracks.iter().all(|track| *track == FULL_VOLUME);
    (!untouched).then(|| CompressMix {
        single: selection(&heard_mix(kinds, state, opening)),
        all: selection(&state.tracks),
    })
}

#[cfg(test)]
mod tests {
    use Opening::{Everything, FullMix, Separate};
    use TrackKind::{Application, Game, Microphone, Mix};

    use super::*;

    const SEPARATE: [TrackKind; 4] = [Mix, Microphone, Game, Application];
    const MUTED: TrackMix = TrackMix {
        mute: true,
        ..FULL_VOLUME
    };

    fn mutes(mix: &[TrackMix]) -> Vec<bool> {
        mix.iter().map(|track| track.mute).collect()
    }

    fn opened() -> ClipMix {
        opening_mix(SEPARATE.len(), None)
    }

    fn opening_mutes(kinds: &[TrackKind], opening: Opening) -> Vec<bool> {
        mutes(&heard_mix(kinds, &opening_mix(kinds.len(), None), opening))
    }

    fn changed(state: &ClipMix, opening: Opening, index: usize, next: TrackMix) -> ClipMix {
        let mut state = state.clone();
        change_track(&SEPARATE, &mut state, opening, index, next);
        state
    }

    fn kept(tracks: &[usize], gains: &[f32]) -> AudioSelection {
        AudioSelection {
            tracks: tracks.into(),
            gains: gains.into(),
        }
    }

    #[test]
    fn the_full_mix_starts_muted_when_the_clip_has_separate_tracks() {
        assert_eq!(
            opening_mutes(&SEPARATE, Separate),
            [true, false, false, false]
        );
    }

    #[test]
    fn a_clip_with_only_the_mix_or_the_mix_and_mic_is_not_muted() {
        assert_eq!(opening_mutes(&[Mix], Separate), [false]);
        assert_eq!(opening_mutes(&[Mix, Microphone], Separate), [false, false]);
    }

    #[test]
    fn one_separate_app_or_game_is_enough_to_mute_the_full_mix() {
        assert_eq!(opening_mutes(&[Mix, Application], Separate), [true, false]);
        assert_eq!(opening_mutes(&[Mix, Game], Separate), [true, false]);
    }

    #[test]
    fn the_setting_off_plays_every_track() {
        assert_eq!(opening_mutes(&SEPARATE, Everything), [false; 4]);
    }

    #[test]
    fn turning_the_full_mix_back_on_sticks_for_the_clip() {
        let heard = heard_mix(&SEPARATE, &opened(), Separate)[0];
        let unmuted = TrackMix {
            mute: false,
            ..heard
        };
        let chosen = changed(&opened(), Separate, 0, unmuted);
        assert!(chosen.full_mix_chosen);
        let reopened = opening_mix(SEPARATE.len(), Some(chosen));
        assert!(!heard_mix(&SEPARATE, &reopened, Separate)[0].mute);
    }

    #[test]
    fn other_changes_keep_the_full_mix_muted_by_the_setting_only() {
        let quiet = TrackMix {
            volume: 0.5,
            ..FULL_VOLUME
        };
        let lowered = changed(
            &opened(),
            Separate,
            0,
            TrackMix {
                mute: true,
                ..quiet
            },
        );
        assert!(!lowered.full_mix_chosen);
        assert_eq!(lowered.tracks[0], quiet);
        let solo = TrackMix {
            solo: true,
            ..FULL_VOLUME
        };
        let soloed = changed(&lowered, Separate, 2, solo);
        assert_eq!(
            mutes(&heard_mix(&SEPARATE, &soloed, Separate)),
            [true, false, false, false]
        );
    }

    #[test]
    fn soloing_the_full_mix_muted_by_the_setting_plays_it_alone() {
        let heard = heard_mix(&SEPARATE, &opened(), Separate)[0];
        let soloed = changed(
            &opened(),
            Separate,
            0,
            TrackMix {
                solo: true,
                ..heard
            },
        );
        let soloed_mix = heard_mix(&SEPARATE, &soloed, Separate);
        assert_eq!(audible_tracks(&soloed_mix), [true, false, false, false]);
        assert_eq!(
            compress_mix(&SEPARATE, &soloed, Separate).map(|mix| mix.single),
            Some(kept(&[0], &[1.0]))
        );
        let released = TrackMix {
            solo: false,
            ..soloed_mix[0]
        };
        assert_eq!(changed(&soloed, Separate, 0, released), opened());
    }

    #[test]
    fn muting_the_soloed_full_mix_is_a_choice_kept_for_the_clip() {
        let silent = TrackMix {
            solo: true,
            ..MUTED
        };
        let soloed = changed(&opened(), Separate, 0, silent);
        let muted = changed(&soloed, Separate, 0, silent);
        assert!(muted.full_mix_chosen);
        assert_eq!(
            audible_tracks(&heard_mix(&SEPARATE, &muted, Separate)),
            [false; 4]
        );
        let released = changed(&muted, Separate, 0, MUTED);
        assert_eq!(audible_tracks(&released.tracks), [false, true, true, true]);
    }

    fn heard(state: &ClipMix, opening: Opening) -> Vec<bool> {
        audible_tracks(&heard_mix(&SEPARATE, state, opening))
    }

    #[test]
    fn the_full_mix_can_open_alone_next_to_any_other_track() {
        let audible = |kinds: &[TrackKind]| {
            let state = opening_mix(kinds.len(), None);
            audible_tracks(&heard_mix(kinds, &state, FullMix))
        };
        assert_eq!(audible(&SEPARATE), [true, false, false, false]);
        assert_eq!(audible(&[Mix, Microphone]), [true, false]);
        assert_eq!(audible(&[Microphone, Game]), [true, true]);
        assert!(!heard_mix(&[Mix], &opening_mix(1, None), FullMix)[0].solo);
    }

    #[test]
    fn soloing_another_track_replaces_the_full_mix_until_it_is_released() {
        let solo = TrackMix {
            solo: true,
            ..FULL_VOLUME
        };
        let soloed = changed(&opened(), FullMix, 2, solo);
        assert_eq!(heard(&soloed, FullMix), [false, false, true, false]);
        let released = changed(&soloed, FullMix, 2, FULL_VOLUME);
        assert_eq!(heard(&released, FullMix), [true, false, false, false]);
    }

    #[test]
    fn a_full_mix_that_opened_alone_can_be_muted_or_joined_by_the_others() {
        let alone = heard_mix(&SEPARATE, &opened(), FullMix)[0];
        let mute = TrackMix {
            mute: true,
            ..alone
        };
        let muted = changed(&opened(), FullMix, 0, mute);
        assert_eq!(heard(&muted, FullMix), [false, true, true, true]);
        let joined = changed(&opened(), FullMix, 0, FULL_VOLUME);
        assert_eq!(heard(&joined, FullMix), [true; 4]);
        assert!(muted.full_mix_chosen && joined.full_mix_chosen);
    }

    #[test]
    fn a_full_mix_soloed_before_the_setting_changed_can_still_be_released() {
        let mut state = opened();
        state.tracks[0].solo = true;
        let released = changed(&state, FullMix, 0, FULL_VOLUME);
        assert_eq!(heard(&released, FullMix), [true; 4]);
    }

    #[test]
    fn a_quieter_full_mix_still_opens_alone() {
        let mut quieter = heard_mix(&SEPARATE, &opened(), FullMix)[0];
        quieter.volume = 0.5;
        let state = changed(&opened(), FullMix, 0, quieter);
        assert!(!state.full_mix_chosen && !state.tracks[0].solo);
        assert_eq!(heard(&state, FullMix), [true, false, false, false]);
        let single = compress_mix(&SEPARATE, &state, FullMix).map(|mix| mix.single);
        assert_eq!(single, Some(kept(&[0], &[0.5])));
    }

    #[test]
    fn a_track_muted_in_a_clip_does_not_come_back_with_the_full_mix() {
        let state = changed(&opened(), Separate, 3, MUTED);
        assert_eq!(heard(&state, FullMix), [false, true, true, false]);
        let single = compress_mix(&SEPARATE, &state, FullMix).map(|mix| mix.single);
        assert_eq!(single, Some(kept(&[1, 2], &[1.0, 1.0])));
    }

    #[test]
    fn a_clip_reopens_with_its_saved_state_unless_its_tracks_changed() {
        let mut stored = ClipMix {
            full_mix_chosen: true,
            ..opened()
        };
        stored.tracks[1].volume = 0.3;
        assert_eq!(opening_mix(4, Some(stored.clone())), stored);
        stored.tracks.remove(0);
        assert!(!opening_mix(4, Some(stored)).full_mix_chosen);
    }

    #[test]
    fn the_export_keeps_track_one_when_only_the_setting_muted_it() {
        assert_eq!(audible_tracks(&opened().tracks), [true; 4]);
        let muted = changed(&opened(), Everything, 0, MUTED);
        assert_eq!(audible_tracks(&muted.tracks), [false, true, true, true]);
    }

    #[test]
    fn an_untouched_clip_is_compressed_with_track_one_alone() {
        assert_eq!(compress_mix(&SEPARATE, &opened(), Separate), None);
    }

    #[test]
    fn a_muted_app_stays_out_of_the_compressed_clip() {
        let muted = changed(&opened(), Separate, 3, MUTED);
        assert_eq!(
            compress_mix(&SEPARATE, &muted, Separate),
            Some(CompressMix {
                single: kept(&[1, 2], &[1.0, 1.0]),
                all: kept(&[0, 1, 2], &[1.0, 1.0, 1.0]),
            })
        );
    }

    #[test]
    fn a_soloed_track_is_compressed_alone_at_its_volume() {
        let solo = TrackMix {
            volume: 0.5,
            mute: false,
            solo: true,
        };
        let soloed = changed(&opened(), Separate, 2, solo);
        assert_eq!(
            compress_mix(&SEPARATE, &soloed, Separate),
            Some(CompressMix {
                single: kept(&[2], &[0.5]),
                all: kept(&[2], &[0.5]),
            })
        );
    }

    #[test]
    fn the_player_only_plays_the_audible_tracks_at_their_volume() {
        let mut state = opened();
        state.tracks[1].volume = 0.4;
        state.tracks[3].mute = true;
        let heard = heard_mix(&SEPARATE, &state, Separate);
        let full = Loudness::kept(100);
        assert_eq!(player_gains(&heard, full), [0.0, 0.4, 1.0, 0.0]);
        assert_eq!(
            player_gains(&heard, Loudness::kept(50)),
            [0.0, 0.2, 0.5, 0.0]
        );
        assert_eq!(player_gains(&heard, full.turned()), [0.0; 4]);
    }

    #[test]
    fn picking_a_volume_brings_the_sound_back() {
        let quiet = Loudness::kept(98);
        assert_eq!(quiet.moved(5.0), Loudness::kept(100));
        assert_eq!(Loudness::kept(3).moved(-5.0), Loudness::kept(0));
        assert_eq!(quiet.turned().moved(-8.0), Loudness::kept(90));
        assert_eq!(quiet.turned().turned(), quiet);
        assert!(quiet.turned().is_silent() && Loudness::kept(0).is_silent());
        assert_ne!(quiet.mute_key(), quiet.turned().mute_key());
    }

    #[test]
    fn a_change_on_a_missing_track_is_ignored() {
        assert_eq!(changed(&opened(), Separate, 4, MUTED), opened());
    }
}

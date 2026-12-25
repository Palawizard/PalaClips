use palaclips_engine::events::Localized;

use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::format::{clock, precise_time};
use crate::view::zoom::Zoom;

// Far enough for what is drawn at this place to be out of sight.
const OUT_OF_SIGHT: f64 = 0.5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Troubles {
    pub no_output: bool,
    pub unreadable_image: bool,
    pub incomplete: bool,
}

impl Troubles {
    // A clip without any sound track has nothing to say about the output.
    pub fn text(self, language: Language, has_sound: bool, waves: Option<&Localized>) -> String {
        let texts = [
            (self.unreadable_image, "player.unreadableImage"),
            (self.incomplete, "player.incomplete"),
            (self.no_output && has_sound, "player.noOutput"),
        ]
        .into_iter()
        .filter(|(there, _)| *there)
        .map(|(_, key)| text(language, key));
        let waves = waves.map(|error| message(language, error));
        texts.chain(waves).collect::<Vec<_>>().join(" ")
    }
}

pub fn place_of(seconds: f64, zoom: Zoom) -> f64 {
    zoom.share_of(seconds)
        .clamp(-OUT_OF_SIGHT, 1.0 + OUT_OF_SIGHT)
}

// Rounded to the pixel: the bar is not drawn again for a move nobody can see.
pub fn played_share(position: f64, zoom: Zoom, width: f32) -> f32 {
    let steps = f64::from(width.max(1.0));
    ((place_of(position, zoom) * steps).round() / steps) as f32
}

pub fn play_key(playing: bool) -> &'static str {
    if playing {
        "player.pause"
    } else {
        "player.play"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Time {
    pub shown: String,
    // The clock is only read out when the clip is paused: it would never be quiet otherwise.
    pub spoken: Option<String>,
}

pub fn time(position: f64, fps: f64, playing: bool) -> Time {
    if playing {
        return Time {
            shown: clock(position),
            spoken: None,
        };
    }
    let precise = precise_time(position, fps);
    Time {
        shown: precise.clone(),
        spoken: Some(precise),
    }
}

pub fn track_name(language: Language, index: usize, title: &str) -> String {
    if title.trim().is_empty() {
        let params = [("number", (index + 1).into())];
        phrase(language, "player.untitled", &params)
    } else {
        title.to_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackState {
    Fine,
    Preparing,
    Damaged,
    TooLate,
    Unreadable,
    Missing,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TrackFindings {
    pub missing: bool,
    pub unreadable: bool,
    pub too_late: bool,
    pub damaged: bool,
    pub preparing: bool,
}

impl TrackFindings {
    // The one that explains most of what is not heard.
    pub fn state(self) -> TrackState {
        if self.missing {
            TrackState::Missing
        } else if self.unreadable {
            TrackState::Unreadable
        } else if self.too_late {
            TrackState::TooLate
        } else if self.damaged {
            TrackState::Damaged
        } else if self.preparing {
            TrackState::Preparing
        } else {
            TrackState::Fine
        }
    }
}

impl TrackState {
    pub fn warns(self) -> bool {
        !matches!(self, Self::Fine | Self::Preparing)
    }

    pub fn message(self, language: Language) -> String {
        let key = match self {
            Self::Fine => return String::new(),
            Self::Preparing => "player.preparing",
            Self::Damaged => "player.trackDamaged",
            Self::TooLate => "player.trackTooLate",
            Self::Unreadable => "player.trackUnreadable",
            Self::Missing => "player.trackMissing",
        };
        text(language, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_says_only_the_worst_of_what_is_found() {
        let all = TrackFindings {
            missing: true,
            unreadable: true,
            too_late: true,
            damaged: true,
            preparing: true,
        };
        let there = TrackFindings {
            missing: false,
            ..all
        };
        let readable = TrackFindings {
            unreadable: false,
            ..there
        };
        let in_time = TrackFindings {
            too_late: false,
            ..readable
        };
        let whole = TrackFindings {
            damaged: false,
            ..in_time
        };
        for (found, state) in [
            (all, TrackState::Missing),
            (there, TrackState::Unreadable),
            (readable, TrackState::TooLate),
            (in_time, TrackState::Damaged),
            (whole, TrackState::Preparing),
            (TrackFindings::default(), TrackState::Fine),
        ] {
            assert_eq!(found.state(), state, "{found:?}");
        }
    }

    #[test]
    fn a_clip_without_sound_does_not_complain_about_the_output() {
        let troubles = Troubles {
            no_output: true,
            unreadable_image: true,
            incomplete: false,
        };
        assert_eq!(
            troubles.text(Language::Fr, true, None),
            "Image illisible à cet endroit du clip. \
             Aucune sortie audio sur ce PC : le clip est lu sans son."
        );
        assert_eq!(
            troubles.text(Language::Fr, false, None),
            "Image illisible à cet endroit du clip."
        );
        assert_eq!(Troubles::default().text(Language::Fr, true, None), "");
        let waves = Localized::new("file_missing");
        assert_eq!(
            troubles.text(Language::Fr, false, Some(&waves)),
            "Image illisible à cet endroit du clip. \
             Ce fichier n'existe plus : il a été supprimé ou déplacé."
        );
    }

    #[test]
    fn the_play_button_names_what_it_will_do() {
        assert_eq!(play_key(true), "player.pause");
        assert_eq!(play_key(false), "player.play");
    }

    #[test]
    fn the_played_part_moves_by_whole_pixels_and_stays_in_the_bar() {
        let whole = Zoom::whole(60.0);
        assert_eq!(played_share(30.0, whole, 200.0), 0.5);
        assert_eq!(played_share(30.1, whole, 200.0), 0.5);
        assert_eq!(played_share(30.2, whole, 200.0), 0.505);
        assert_eq!(played_share(90.0, whole, 200.0), 1.0);
        assert_eq!(played_share(-1.0, whole, 200.0), 0.0);
        assert_eq!(played_share(30.0, Zoom::whole(0.0), 200.0), 0.0);
        assert_eq!(played_share(30.0, whole, 0.0), 1.0);
    }

    #[test]
    fn a_moment_far_out_of_sight_stays_close_to_the_bar() {
        let zoom = Zoom::whole(3600.0).closer(3600.0, 0.5);
        assert_eq!(place_of(1800.0, zoom), 0.5);
        assert_eq!((place_of(0.0, zoom), place_of(3600.0, zoom)), (-0.5, 1.5));
    }

    #[test]
    fn the_time_is_precise_and_read_out_only_when_paused() {
        let playing = time(61.5, 60.0, true);
        assert_eq!(playing.shown, clock(61.5));
        assert_eq!(playing.spoken, None);
        let paused = time(61.5, 60.0, false);
        assert_eq!(paused.shown, precise_time(61.5, 60.0));
        assert_ne!(paused.shown, playing.shown);
        assert_eq!(paused.spoken, Some(paused.shown.clone()));
    }

    #[test]
    fn a_track_without_a_title_is_named_by_its_number() {
        assert_eq!(track_name(Language::Fr, 2, "  "), "Piste 3");
        assert_eq!(track_name(Language::Fr, 2, "Discord"), "Discord");
    }

    #[test]
    fn a_track_that_prepares_says_so_without_warning() {
        assert_eq!(TrackState::Fine.message(Language::Fr), "");
        assert!(!TrackState::Fine.warns());
        let preparing = TrackState::Preparing;
        assert_eq!(preparing.message(Language::Fr), "Préparation des pistes…");
        assert!(!preparing.warns());
        for (state, told) in [
            (
                TrackState::Damaged,
                "Son abîmé par endroits : remplacé par du silence",
            ),
            (
                TrackState::TooLate,
                "Piste trop décalée dans le fichier : lue sans son",
            ),
            (TrackState::Unreadable, "Format audio non pris en charge"),
            (TrackState::Missing, "Cette piste n'est pas dans le fichier"),
        ] {
            assert_eq!(state.message(Language::Fr), told);
            assert!(state.warns());
        }
    }
}

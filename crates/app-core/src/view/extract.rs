use std::path::Path;

use palaclips_engine::events::{Localized, TrackKind};

use crate::clips::ClipMix;
use crate::export::ExportInput;
use crate::i18n::{Language, phrase, text};
use crate::view::alerts::message;
use crate::view::cut::Cut;
use crate::view::format::{clock, precise_time};
use crate::view::mix::audible_tracks;

pub const MODE_KEYS: [&str; 2] = ["export.fast", "export.precise"];
pub const SOUND_KEYS: [&str; 2] = ["export.separate", "export.mixed"];

pub fn range_label(language: Language, range: &str, length: &str) -> String {
    format!("{} {range}, {length}", text(language, "export.title"))
}

pub fn exported_label(language: Language, path: &str) -> String {
    let name = Path::new(path).file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    phrase(language, "export.done", &[("name", name.into())])
}

// The failure comes first, then what the exported file misses.
pub fn export_troubles(
    language: Language,
    error: Option<&Localized>,
    warnings: &[Localized],
) -> String {
    let told = error.into_iter().chain(warnings);
    let told: Vec<String> = told.map(|trouble| message(language, trouble)).collect();
    told.join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractTexts {
    pub range: String,
    pub length: String,
    pub label: String,
    pub mode_help: String,
    pub options: String,
    pub warning: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extract {
    pub name: String,
    pub precise: bool,
    pub mixed: bool,
    // Until someone picks tracks here, they follow the mix of the player.
    picked: Option<Vec<usize>>,
}

impl Extract {
    pub fn new(clip_name: &str, language: Language) -> Self {
        Self {
            name: format!("{clip_name}_{}", text(language, "export.suffix")),
            ..Self::default()
        }
    }

    pub fn pick_mode(&mut self, index: usize) {
        self.precise = MODE_KEYS.get(index) == Some(&"export.precise");
    }

    pub fn mode(&self) -> usize {
        usize::from(self.precise)
    }

    pub fn pick_sound(&mut self, index: usize) {
        self.mixed = SOUND_KEYS.get(index) == Some(&"export.mixed");
    }

    pub fn sound(&self) -> usize {
        usize::from(self.mixed)
    }

    pub fn tracks(&self, mix: &ClipMix) -> Vec<usize> {
        self.picked.clone().unwrap_or_else(|| {
            let audible = audible_tracks(&mix.tracks).into_iter().enumerate();
            audible
                .filter_map(|(index, on)| on.then_some(index))
                .collect()
        })
    }

    pub fn follows_mix(&self) -> bool {
        self.picked.is_none()
    }

    pub fn follow_mix(&mut self) {
        self.picked = None;
    }

    pub fn toggle(&mut self, index: usize, mix: &ClipMix) {
        let mut tracks = self.tracks(mix);
        match tracks.binary_search(&index) {
            Ok(place) => {
                tracks.remove(place);
            }
            Err(place) => tracks.insert(place, index),
        }
        self.picked = Some(tracks);
    }

    pub fn is_ready(&self) -> bool {
        !self.name.trim().is_empty()
    }

    pub fn warning(&self, kinds: &[TrackKind], mix: &ClipMix) -> Option<&'static str> {
        let tracks = self.tracks(mix);
        if tracks.is_empty() {
            return (!kinds.is_empty()).then_some("export.noTracks");
        }
        let keeps = |wanted: &[TrackKind]| {
            let kinds = tracks.iter().filter_map(|index| kinds.get(*index));
            kinds.into_iter().any(|kind| wanted.contains(kind))
        };
        let doubled = self.mixed
            && keeps(&[TrackKind::Mix])
            && keeps(&[TrackKind::Application, TrackKind::Game]);
        doubled.then_some("export.mixDoubled")
    }

    pub fn texts(
        &self,
        language: Language,
        cut: Cut,
        fps: f64,
        kinds: &[TrackKind],
        mix: &ClipMix,
    ) -> ExtractTexts {
        let time = |seconds| {
            if self.precise {
                precise_time(seconds, fps)
            } else {
                clock(seconds)
            }
        };
        let range = format!("{} → {}", time(cut.start), time(cut.end));
        let length = [("value", time(cut.length()).into())];
        let length = phrase(language, "export.duration", &length);
        let options = [
            ("count", self.tracks(mix).len().into()),
            ("total", kinds.len().into()),
        ];
        let warning = self.warning(kinds, mix);
        ExtractTexts {
            label: range_label(language, &range, &length),
            range,
            length,
            mode_help: text(
                language,
                if self.precise {
                    "export.preciseHelp"
                } else {
                    "export.fastHelp"
                },
            ),
            options: phrase(language, "export.options", &options),
            warning: warning.map(|key| text(language, key)).unwrap_or_default(),
        }
    }

    pub fn request(&self, path: &str, cut: Cut, mix: &ClipMix, language: Language) -> ExportInput {
        let tracks = self.tracks(mix);
        let volume = |index: &usize| mix.tracks.get(*index).map_or(1.0, |track| track.volume);
        ExportInput {
            path: path.to_owned(),
            name: self.name.trim().to_owned(),
            start_secs: cut.start,
            end_secs: cut.end,
            precise: self.precise,
            gains: tracks.iter().map(volume).collect(),
            tracks,
            mix: self.mixed,
            mix_title: text(language, "tracks.mix"),
        }
    }
}

#[cfg(test)]
mod tests {
    use TrackKind::{Application, Microphone, Mix};

    use super::*;
    use crate::view::mix::{FULL_VOLUME, opening_mix};

    const KINDS: [TrackKind; 3] = [Mix, Microphone, Application];
    const CUT: Cut = Cut {
        start: 2.0,
        end: 5.0,
    };

    fn extract() -> Extract {
        Extract::new("Fortnite", Language::Fr)
    }

    fn quiet_app() -> ClipMix {
        let mut mix = opening_mix(KINDS.len(), None);
        mix.tracks[1].mute = true;
        mix.tracks[2].volume = 0.5;
        mix
    }

    #[test]
    fn the_extract_is_described_with_the_precision_of_its_mode() {
        let mut extract = extract();
        let fast = extract.texts(Language::Fr, CUT, 60.0, &KINDS, &quiet_app());
        assert_eq!(fast.range, format!("{} → {}", clock(2.0), clock(5.0)));
        assert_eq!(fast.length, format!("Durée {}", clock(3.0)));
        assert_eq!(
            fast.label,
            range_label(Language::Fr, &fast.range, &fast.length)
        );
        assert_eq!(fast.options, "Pistes 2/3");
        assert!(fast.mode_help.starts_with("Rapide"));
        assert_eq!(fast.warning, "");
        extract.pick_mode(1);
        let precise = extract.texts(Language::Fr, CUT, 60.0, &KINDS, &quiet_app());
        let time = |seconds| precise_time(seconds, 60.0);
        assert_eq!(precise.range, format!("{} → {}", time(2.0), time(5.0)));
        assert_ne!(precise.range, fast.range);
        assert!(precise.mode_help.starts_with("Précise"));
    }

    #[test]
    fn what_went_wrong_with_an_export_comes_before_what_its_file_misses() {
        let failed = Localized::new("disk_full");
        let late = [Localized::new("export_sound_late").with("tracks", "2")];
        let alone = export_troubles(Language::Fr, None, &late);
        assert!(alone.starts_with("Du son manque"), "{alone}");
        let both = export_troubles(Language::Fr, Some(&failed), &late);
        assert!(both.ends_with(&format!(" {alone}")), "{both}");
        assert_ne!(both, format!(" {alone}"));
        assert_eq!(export_troubles(Language::Fr, None, &[]), "");
        assert_eq!(
            exported_label(Language::Fr, "C:\\Clips\\Fortnite_extrait.mp4"),
            "Exporté : Fortnite_extrait.mp4"
        );
    }

    #[test]
    fn the_kept_tracks_follow_the_mix_until_one_is_picked() {
        let mut extract = extract();
        let mut mix = quiet_app();
        assert_eq!(extract.tracks(&mix), [0, 2]);
        extract.toggle(1, &mix);
        assert_eq!(extract.tracks(&mix), [0, 1, 2]);
        extract.toggle(0, &mix);
        mix.tracks[2].mute = true;
        assert_eq!(extract.tracks(&mix), [1, 2]);
        assert!(!extract.follows_mix());
        extract.follow_mix();
        assert_eq!(extract.tracks(&mix), [0]);
    }

    #[test]
    fn the_request_carries_the_cut_and_the_volume_of_each_kept_track() {
        let request = extract().request("a.mp4", CUT, &quiet_app(), Language::Fr);
        assert_eq!(request.name, "Fortnite_extrait");
        assert_eq!((request.start_secs, request.end_secs), (2.0, 5.0));
        assert_eq!(request.tracks, [0, 2]);
        assert_eq!(request.gains, [1.0, 0.5]);
        assert!(!request.precise && !request.mix);
    }

    #[test]
    fn a_name_made_of_spaces_cannot_be_exported() {
        let mut extract = extract();
        assert!(extract.is_ready());
        extract.name = "  ".into();
        assert!(!extract.is_ready());
    }

    #[test]
    fn a_silent_or_doubled_extract_is_announced() {
        let mix = opening_mix(KINDS.len(), None);
        let mut extract = extract();
        assert_eq!(extract.warning(&KINDS, &mix), None);
        extract.mixed = true;
        assert_eq!(extract.warning(&KINDS, &mix), Some("export.mixDoubled"));
        extract.toggle(2, &mix);
        assert_eq!(extract.warning(&KINDS, &mix), None);
        extract.toggle(0, &mix);
        extract.toggle(1, &mix);
        assert_eq!(extract.warning(&KINDS, &mix), Some("export.noTracks"));
        let silent = opening_mix(0, None);
        assert_eq!(self::extract().warning(&[], &silent), None);
    }

    #[test]
    fn the_mode_and_the_sound_are_picked_by_their_place_in_the_menu() {
        let mut extract = extract();
        for (index, precise) in [(1, true), (0, false), (7, false)] {
            extract.pick_mode(index);
            extract.pick_sound(index);
            assert_eq!((extract.precise, extract.mixed), (precise, precise));
            let chosen = (MODE_KEYS[extract.mode()], SOUND_KEYS[extract.sound()]);
            let expected = if precise {
                ("export.precise", "export.mixed")
            } else {
                ("export.fast", "export.separate")
            };
            assert_eq!(chosen, expected);
        }
        for key in MODE_KEYS.into_iter().chain(SOUND_KEYS) {
            assert_ne!(text(Language::Fr, key), key);
        }
        let label = range_label(Language::Fr, "0:02 → 0:05", "3 s");
        assert_eq!(
            label,
            format!("{} 0:02 → 0:05, 3 s", text(Language::Fr, "export.title"))
        );
    }

    #[test]
    fn an_untouched_mix_keeps_every_track() {
        let mix = opening_mix(2, None);
        assert_eq!(mix.tracks, [FULL_VOLUME; 2]);
        assert_eq!(extract().tracks(&mix), [0, 1]);
    }
}

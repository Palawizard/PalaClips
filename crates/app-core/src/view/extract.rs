use palaclips_engine::events::TrackKind;

use crate::clips::ClipMix;
use crate::export::ExportInput;
use crate::i18n::{Language, text};
use crate::view::cut::Cut;
use crate::view::drafts::{DraftMix, DraftRequest};
use crate::view::mix::audible_tracks;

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

pub fn compress_request(path: &str, cut: Cut, duration: f64, mix: DraftMix) -> DraftRequest {
    let part = (!cut.is_whole(duration)).then_some(cut);
    DraftRequest {
        path: path.to_owned(),
        start_secs: part.map_or(0.0, |cut| cut.start),
        end_secs: part.map(|cut| cut.end),
        mix,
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
    fn a_whole_clip_is_compressed_without_bounds() {
        let ask = |cut| compress_request("a.mp4", cut, 30.0, DraftMix::Stored);
        let whole = ask(Cut::whole(30.0));
        assert_eq!((whole.start_secs, whole.end_secs), (0.0, None));
        let part = ask(CUT);
        assert_eq!((part.start_secs, part.end_secs), (2.0, Some(5.0)));
    }

    #[test]
    fn an_untouched_mix_keeps_every_track() {
        let mix = opening_mix(2, None);
        assert_eq!(mix.tracks, [FULL_VOLUME; 2]);
        assert_eq!(extract().tracks(&mix), [0, 1]);
    }
}

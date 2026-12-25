use std::collections::VecDeque;
use std::path::Path;

use crate::audio::{CHANNELS, JITTER_FRAMES, SAMPLE_RATE};

const LONGEST_WAIT_FRAMES: i64 = 10 * SAMPLE_RATE as i64;

#[derive(Debug, Default)]
pub(super) struct Mixer {
    mixed: VecDeque<f32>,
    origin: i64,
    tracks: Vec<Track>,
}

#[derive(Debug, Clone, Default)]
struct Track {
    reached: Option<i64>,
    lost_at: Option<i64>,
}

impl Mixer {
    pub(super) fn new(tracks: usize) -> Self {
        Self {
            mixed: VecDeque::new(),
            origin: 0,
            tracks: vec![Track::default(); tracks],
        }
    }

    pub(super) fn add(&mut self, track: usize, first: i64, samples: &[f32], gain: f32) {
        let Some(known) = self.tracks.get_mut(track) else {
            return;
        };
        let first = known
            .reached
            .filter(|reached| first.abs_diff(*reached) <= JITTER_FRAMES)
            .unwrap_or(first);
        let end = first + (samples.len() / CHANNELS) as i64;
        let from = known.reached.unwrap_or(self.origin).max(self.origin);
        if self.origin > first.max(known.reached.unwrap_or(first)) && self.origin > 0 {
            known.lost_at.get_or_insert(first);
        }
        known.reached = Some(known.reached.map_or(end, |reached| reached.max(end)));
        let skip = ((from - first).max(0) as usize * CHANNELS).min(samples.len());
        let samples = &samples[skip..];
        if samples.is_empty() {
            return;
        }
        let offset = (first.max(from) - self.origin) as usize * CHANNELS;
        if self.mixed.len() < offset + samples.len() {
            self.mixed.resize(offset + samples.len(), 0.0);
        }
        for (slot, sample) in self.mixed.range_mut(offset..).zip(samples) {
            *slot += sample * gain;
        }
    }

    pub(super) fn take(&mut self, all: bool) -> Vec<f32> {
        let held = (self.mixed.len() / CHANNELS) as i64;
        let ready = if all {
            held
        } else {
            let reached = self.tracks.iter().map(|track| track.reached.unwrap_or(0));
            let slowest = reached.min().unwrap_or(self.origin) - self.origin;
            slowest.max(held - LONGEST_WAIT_FRAMES).clamp(0, held)
        };
        self.origin += ready;
        self.mixed
            .drain(..ready as usize * CHANNELS)
            .map(|sample| sample.clamp(-1.0, 1.0))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn lose_sound_of(&mut self, late: usize) {
        let long = vec![0.5; 12 * SAMPLE_RATE as usize * CHANNELS];
        for track in (0..self.tracks.len()).filter(|track| *track != late) {
            self.add(track, 0, &long, 1.0);
        }
        self.take(false);
        self.add(late, 0, &[0.5; 8], 1.0);
    }

    pub(super) fn late_tracks(
        &self,
        source: &Path,
        begin: f64,
        track_of: impl Fn(usize) -> usize,
    ) -> Vec<usize> {
        let lost = self.tracks.iter().enumerate();
        lost.filter_map(|(slot, track)| {
            let at_secs = begin + track.lost_at? as f64 / f64::from(SAMPLE_RATE);
            let track = track_of(slot);
            tracing::warn!(
                source = %source.display(),
                track = track + 1,
                at_secs,
                "sound came more than 10 s after the other tracks, missing from the mix"
            );
            Some(track)
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_tracks_add_up_and_wait_for_the_slowest_track() {
        let mut mixer = Mixer::new(2);
        mixer.add(0, 0, &[0.25; 8], 1.0);
        assert!(mixer.take(false).is_empty());
        mixer.add(1, 0, &[1.0; 4], 0.5);
        assert_eq!(mixer.take(false), [0.75; 4]);
        mixer.add(1, 2, &[0.5; 4], 1.0);
        assert_eq!(mixer.take(false), [0.75; 4]);
        assert!(mixer.take(true).is_empty());
    }

    #[test]
    fn a_loud_mix_is_clamped_and_samples_before_the_cut_are_dropped() {
        let mut mixer = Mixer::new(2);
        mixer.add(0, -2, &[0.9; 8], 1.0);
        mixer.add(1, 0, &[0.9; 4], 1.0);
        assert_eq!(mixer.take(true), [1.0; 4]);
    }

    #[test]
    fn a_track_that_stops_early_does_not_hold_the_whole_mix_in_memory() {
        let second = SAMPLE_RATE as usize;
        let mut mixer = Mixer::new(2);
        mixer.add(1, 0, &vec![0.25; second * CHANNELS], 1.0);
        let mut mixed = Vec::new();
        for index in 0..60 {
            let first = (index * second) as i64;
            mixer.add(0, first, &vec![0.5; second * CHANNELS], 1.0);
            mixed.extend(mixer.take(false));
            assert!(mixer.mixed.len() <= LONGEST_WAIT_FRAMES as usize * CHANNELS);
        }
        mixed.extend(mixer.take(true));
        assert_eq!(mixed.len(), 60 * second * CHANNELS);
        assert!(mixed[..second * CHANNELS].iter().all(|s| *s == 0.75));
        assert!(mixed[second * CHANNELS..].iter().all(|s| *s == 0.5));
    }

    #[test]
    fn dates_rounded_by_the_file_leave_neither_hole_nor_double_sound() {
        let mut mixer = Mixer::new(1);
        mixer.add(0, 0, &[0.5; 2_000], 1.0);
        mixer.add(0, 1_020, &[0.5; 2_000], 1.0);
        mixer.add(0, 1_990, &[0.5; 2_000], 1.0);
        assert_eq!(mixer.take(true), [0.5; 6_000]);
    }

    #[test]
    fn a_real_silence_stays_and_repeated_sound_is_heard_once() {
        let mut mixer = Mixer::new(1);
        mixer.add(0, 0, &[0.5; 2_000], 1.0);
        mixer.add(0, 0, &[0.5; 4_000], 1.0);
        mixer.add(0, 3_000, &[0.5; 2_000], 1.0);
        let expected = [vec![0.5; 4_000], vec![0.0; 2_000], vec![0.5; 2_000]].concat();
        assert_eq!(mixer.take(true), expected);
    }

    #[test]
    fn a_track_too_far_behind_is_heard_again_once_it_catches_up() {
        let second = SAMPLE_RATE as usize;
        let mut mixer = Mixer::new(2);
        mixer.add(0, 0, &vec![0.5; 12 * second * CHANNELS], 1.0);
        assert_eq!(mixer.take(false).len(), 2 * second * CHANNELS);
        mixer.add(1, second as i64, &vec![0.25; 2 * second * CHANNELS], 1.0);
        let heard = mixer.take(false);
        assert_eq!(heard, vec![0.75; second * CHANNELS]);
    }

    #[test]
    fn only_a_track_that_lost_sound_is_named_late() {
        let second = SAMPLE_RATE as usize;
        let source = Path::new("clip.mp4");
        let mut mixer = Mixer::new(3);
        mixer.add(0, -4, &[0.5; 16], 1.0);
        mixer.add(1, 0, &[0.5; 8], 1.0);
        mixer.add(2, 0, &[0.5; 8], 1.0);
        mixer.take(false);
        mixer.add(1, 0, &[0.5; 8], 1.0);
        assert!(mixer.late_tracks(source, 0.0, |slot| slot).is_empty());
        mixer.add(0, 4, &vec![0.5; 12 * second * CHANNELS], 1.0);
        mixer.add(1, 4, &vec![0.5; 12 * second * CHANNELS], 1.0);
        mixer.take(false);
        mixer.add(2, 4, &vec![0.25; second * CHANNELS], 1.0);
        assert_eq!(mixer.late_tracks(source, 0.0, |slot| slot + 5), [7]);
    }
}

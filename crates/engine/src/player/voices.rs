use std::collections::VecDeque;

use crate::audio::JITTER_FRAMES;
pub use crate::audio::{CHANNELS, SAMPLE_RATE as RATE};

const RAMP_SECS: f32 = 0.015;
const SILENCE: f32 = 1e-4;
const MISSED_FRAMES: usize = RATE as usize;
const LATE_TRACK_FRAMES: usize = 2 * RATE as usize;
const MOST_AWAY_FRAMES: i64 = 60 * RATE as i64;
pub const MOST_SOUND_AHEAD: usize = 10 * RATE as usize;
const LONGEST_HOLE_FRAMES: i64 = (MOST_SOUND_AHEAD + LATE_TRACK_FRAMES) as i64 + RATE as i64;

#[derive(Debug)]
struct Voice {
    samples: VecDeque<f32>,
    started: bool,
    misplaced: bool,
    late: bool,
    overlapping: bool,
    missed: usize,
    missed_known: bool,
    left_behind: bool,
    gain: f32,
    target: f32,
}

impl Voice {
    fn frames(&self) -> usize {
        self.samples.len() / CHANNELS
    }
}

#[derive(Debug)]
pub struct Voices {
    voices: Vec<Voice>,
    origin: i64,
    position: i64,
    reached: i64,
    ended: bool,
}

impl Voices {
    pub fn new(gains: &[f32]) -> Self {
        let voices = gains
            .iter()
            .map(|gain| Voice {
                samples: VecDeque::new(),
                started: false,
                misplaced: false,
                late: false,
                overlapping: false,
                missed: 0,
                missed_known: false,
                left_behind: false,
                gain: *gain,
                target: *gain,
            })
            .collect();
        Self {
            voices,
            origin: 0,
            position: 0,
            reached: 0,
            ended: false,
        }
    }

    pub fn position(&self) -> i64 {
        self.position
    }

    pub fn set_gains(&mut self, gains: &[f32]) {
        for (voice, gain) in self.voices.iter_mut().zip(gains) {
            voice.target = *gain;
        }
    }

    pub fn seek(&mut self, frame: i64) {
        self.origin = frame;
        self.position = frame;
        self.reached = frame;
        self.ended = false;
        for voice in &mut self.voices {
            voice.samples.clear();
            voice.started = false;
            voice.missed = 0;
            voice.left_behind = false;
            voice.gain = voice.target;
        }
    }

    pub fn reach(&mut self, frame: i64) {
        if frame.saturating_sub(self.reached) <= MOST_AWAY_FRAMES {
            self.reached = self.reached.max(frame);
        }
    }

    pub fn end(&mut self, frame: i64) {
        self.reached = self.reached.max(frame);
        self.ended = true;
    }

    pub fn push(&mut self, track: usize, first: i64, samples: &[f32]) {
        let Some(voice) = self.voices.get_mut(track) else {
            return;
        };
        let next = self.position + voice.frames() as i64;
        let first = if voice.started && first.abs_diff(next) <= JITTER_FRAMES {
            next
        } else {
            first
        };
        let misplaced = first.saturating_sub(next) > LONGEST_HOLE_FRAMES
            || next.saturating_sub(first) > MOST_AWAY_FRAMES;
        if misplaced && !voice.misplaced {
            let at_secs = first as f64 / f64::from(RATE);
            tracing::warn!(
                track = track + 1,
                at_secs,
                "sound with a wrong date, replaced by silence"
            );
        }
        voice.misplaced = misplaced;
        if misplaced {
            return;
        }
        let known = ((next - first).max(0) as usize * CHANNELS).min(samples.len());
        let repeated = known > 0 && self.position > self.origin;
        let late = repeated && first < self.position;
        if late && !voice.late {
            tracing::warn!(track = track + 1, "sound came too late, skipped");
        }
        voice.late = late;
        let overlapping = repeated && !late;
        if overlapping && !voice.overlapping {
            tracing::warn!(track = track + 1, "sound over another one, skipped");
        }
        voice.overlapping = overlapping;
        if late {
            let passed = (self.position - first) as usize;
            voice.missed += passed.min(samples.len() / CHANNELS);
        }
        let gap = (first - next).max(0) as usize * CHANNELS;
        voice.samples.extend(std::iter::repeat_n(0.0, gap));
        voice.samples.extend(&samples[known..]);
        if known < samples.len() {
            voice.started = true;
            voice.left_behind = false;
        }
    }

    pub fn newly_missed(&mut self) -> Option<usize> {
        let missed = |voice: &Voice| voice.missed >= MISSED_FRAMES && !voice.missed_known;
        let track = self.voices.iter().position(missed)?;
        self.voices[track].missed_known = true;
        Some(track)
    }

    pub fn leave_behind(&mut self, least: usize) -> bool {
        let mut left = false;
        for (index, voice) in self.voices.iter_mut().enumerate() {
            if !voice.left_behind && voice.frames() < least {
                voice.left_behind = true;
                left = true;
                tracing::warn!(
                    track = index + 1,
                    "audio track is late, no longer waited for"
                );
            }
        }
        left
    }

    pub fn buffered(&self) -> usize {
        let silent = (self.reached - self.position).max(0) as usize;
        let frames = || self.voices.iter().map(Voice::frames);
        let longest = frames().max().unwrap_or(0).max(silent);
        if self.ended {
            return longest;
        }
        let awaited = self.voices.iter().filter(|voice| !voice.left_behind);
        awaited
            .map(Voice::frames)
            .min()
            .unwrap_or(longest)
            .max(longest.saturating_sub(LATE_TRACK_FRAMES))
    }

    pub fn finished(&self) -> bool {
        self.ended && self.buffered() == 0
    }

    pub fn read(&mut self, out: &mut [f32]) -> usize {
        out.fill(0.0);
        let frames = self.buffered().min(out.len() / CHANNELS);
        let step = 1.0 - (-1.0 / (RAMP_SECS * RATE as f32)).exp();
        for voice in &mut self.voices {
            let taken = voice.frames().min(frames) * CHANNELS;
            let mut samples = voice.samples.drain(..taken);
            for frame in out[..frames * CHANNELS].chunks_exact_mut(CHANNELS) {
                voice.gain += (voice.target - voice.gain) * step;
                if (voice.target - voice.gain).abs() < SILENCE {
                    voice.gain = voice.target;
                }
                for slot in frame {
                    *slot += samples.next().unwrap_or(0.0) * voice.gain;
                }
            }
        }
        for sample in &mut out[..frames * CHANNELS] {
            *sample = sample.clamp(-1.0, 1.0);
        }
        self.position += frames as i64;
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn played(voices: &mut Voices, frames: usize) -> Vec<f32> {
        let mut out = vec![9.0; frames * CHANNELS];
        let read = voices.read(&mut out);
        out.truncate(read * CHANNELS);
        out
    }

    #[test]
    fn tracks_add_up_with_their_gain_and_never_clip() {
        let mut voices = Voices::new(&[1.0, 0.5]);
        voices.push(0, 0, &[0.25, 0.25, 0.9, -0.9]);
        voices.push(1, 0, &[0.5, 0.5, 0.9, -0.9]);
        assert_eq!(played(&mut voices, 2), [0.5, 0.5, 1.0, -1.0]);
        assert_eq!(voices.position(), 2);
    }

    #[test]
    fn playback_waits_for_the_slowest_track_until_the_end_of_the_file() {
        let mut voices = Voices::new(&[1.0, 1.0]);
        voices.push(0, 0, &[0.5; 8]);
        assert_eq!(voices.buffered(), 0);
        voices.push(1, 0, &[0.25; 4]);
        assert_eq!(played(&mut voices, 8), [0.75; 4]);
        voices.end(0);
        assert!(!voices.finished());
        assert_eq!(played(&mut voices, 8), [0.5; 4]);
        assert!(voices.finished());
    }

    #[test]
    fn a_track_that_stops_before_the_others_does_not_stop_playback() {
        let late = LATE_TRACK_FRAMES;
        let mut voices = Voices::new(&[1.0, 1.0]);
        voices.push(0, 0, &vec![0.5; (late + 10) * CHANNELS]);
        voices.push(1, 0, &[0.25; 4]);
        assert_eq!(
            played(&mut voices, 20),
            [vec![0.75; 4], vec![0.5; 16]].concat()
        );
        voices.push(1, 1_010, &[0.25; 2]);
        let heard = played(&mut voices, 2_000);
        assert_eq!(heard.len(), 1_001 * CHANNELS);
        assert_eq!(heard[1_998..], [0.5, 0.5, 0.75, 0.75]);
    }

    #[test]
    fn a_track_left_behind_is_silent_until_its_sound_comes_back() {
        let sound = |level: f32, frames: usize| vec![level; frames * CHANNELS];
        let mut voices = Voices::new(&[1.0, 1.0]);
        voices.push(0, 0, &sound(0.5, 6_000));
        voices.push(1, 0, &sound(0.25, 1_000));
        assert_eq!(played(&mut voices, 9_000), sound(0.75, 1_000));
        assert!(voices.leave_behind(1));
        assert!(!voices.leave_behind(1));
        assert_eq!(played(&mut voices, 2_000), sound(0.5, 2_000));
        voices.push(1, 1_000, &sound(0.25, 1_000));
        assert_eq!(voices.buffered(), 3_000);
        voices.push(1, 2_000, &sound(0.25, 2_000));
        assert_eq!(played(&mut voices, 9_000), sound(0.75, 1_000));
        assert!(voices.leave_behind(1));
        voices.seek(0);
        voices.push(0, 0, &sound(0.5, 1_000));
        assert_eq!(voices.buffered(), 0);
    }

    #[test]
    fn a_track_that_always_comes_too_late_is_told_once() {
        let half = RATE as usize / 2;
        let mut voices = Voices::new(&[1.0, 1.0]);
        voices.push(0, 0, &vec![0.5; 6 * RATE as usize * CHANNELS]);
        played(&mut voices, 4 * RATE as usize);
        assert_eq!(voices.newly_missed(), None);
        voices.push(1, 0, &vec![0.5; half * CHANNELS]);
        assert_eq!(voices.newly_missed(), None);
        voices.push(1, half as i64, &vec![0.5; half * CHANNELS]);
        assert_eq!(voices.newly_missed(), Some(1));
        voices.push(1, 2 * half as i64, &vec![0.5; half * CHANNELS]);
        assert_eq!(voices.newly_missed(), None);
    }

    #[test]
    fn a_sound_that_overlaps_the_one_before_is_not_too_late() {
        let second = RATE as usize;
        let mut voices = Voices::new(&[1.0]);
        for _ in 0..4 {
            voices.push(0, 0, &vec![0.5; second * CHANNELS]);
            voices.push(0, 10, &vec![0.5; second * CHANNELS]);
            played(&mut voices, 5);
        }
        assert_eq!(voices.newly_missed(), None);
    }

    #[test]
    fn a_sound_with_an_absurd_time_is_left_out() {
        for position in [0, 48_000] {
            let mut voices = Voices::new(&[1.0]);
            voices.seek(position);
            for absurd in [i64::MIN, 10 * 3_600 * i64::from(RATE), i64::MAX] {
                voices.push(0, absurd, &[0.5; 4]);
            }
            assert_eq!(voices.buffered(), 0);
            voices.push(0, position, &[0.25; 4]);
            assert_eq!(played(&mut voices, 4), [0.25; 4]);
        }
    }

    #[test]
    fn a_sound_dated_too_late_does_not_hide_the_next_ones() {
        let late = 30 * i64::from(RATE);
        let mut voices = Voices::new(&[1.0]);
        voices.push(0, 0, &[0.5; 600]);
        voices.push(0, late, &[0.9; 600]);
        voices.push(0, 600, &[0.25; 600]);
        voices.end(900);
        let heard = played(&mut voices, 2_000);
        assert_eq!(heard.len(), 900 * CHANNELS);
        assert_eq!(heard[..600], [0.5; 600]);
        assert_eq!(heard[600..1_200], [0.0; 600]);
        assert_eq!(heard[1_200..], [0.25; 600]);
    }

    #[test]
    fn only_a_hole_longer_than_what_is_read_ahead_is_refused() {
        let longest = 13 * i64::from(RATE);
        for (first, kept) in [(longest, true), (longest + 1, false)] {
            let mut voices = Voices::new(&[1.0]);
            voices.push(0, first, &[0.5; 4]);
            assert_eq!(voices.buffered() > 0, kept, "{first}");
        }
    }

    #[test]
    fn a_track_is_heard_again_after_a_long_silence() {
        let second = RATE as usize;
        let mut voices = Voices::new(&[0.0, 1.0]);
        for at in 0..30 {
            voices.push(0, (at * second) as i64, &vec![0.5; second * CHANNELS]);
            while voices.buffered() >= MOST_SOUND_AHEAD {
                assert_eq!(played(&mut voices, second), vec![0.0; second * CHANNELS]);
            }
        }
        voices.push(1, 30 * second as i64, &[0.25; 4]);
        voices.end(0);
        let heard = played(&mut voices, 30 * second);
        assert_eq!(heard[heard.len() - 4..], [0.25; 4]);
    }

    #[test]
    fn an_image_with_an_absurd_time_does_not_lengthen_the_clip() {
        let mut voices = Voices::new(&[]);
        for image in [2, i64::MAX, i64::MIN, 4] {
            voices.reach(image);
        }
        voices.end(6);
        assert_eq!(played(&mut voices, 10), [0.0; 12]);
        assert!(voices.finished());
    }

    #[test]
    fn a_clip_without_sound_is_silent_up_to_its_last_image() {
        let mut voices = Voices::new(&[]);
        assert_eq!(voices.buffered(), 0);
        voices.reach(4);
        assert_eq!(played(&mut voices, 3), [0.0; 6]);
        voices.end(6);
        assert_eq!(played(&mut voices, 10), [0.0; 6]);
        assert!(voices.finished());
    }

    #[test]
    fn what_is_missing_is_silent_in_the_output() {
        let mut voices = Voices::new(&[1.0]);
        voices.push(0, 0, &[0.5; 2]);
        let mut out = [9.0; 6];
        assert_eq!(voices.read(&mut out), 1);
        assert_eq!(out, [0.5, 0.5, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_hole_in_a_track_is_silent_and_keeps_the_rest_in_place() {
        let mut voices = Voices::new(&[1.0]);
        voices.push(0, 0, &[0.5; 2]);
        voices.push(0, 1_001, &[0.25; 2]);
        let heard = played(&mut voices, 2_000);
        assert_eq!(heard.len(), 1_002 * CHANNELS);
        assert_eq!(heard[..4], [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(heard[2_000..], [0.0, 0.0, 0.25, 0.25]);
    }

    #[test]
    fn a_rounded_timestamp_leaves_no_hole_between_two_packets() {
        let mut voices = Voices::new(&[1.0]);
        voices.push(0, 0, &[0.5; 4]);
        voices.push(0, 3, &[0.5; 4]);
        voices.push(0, 3, &[0.5; 4]);
        assert_eq!(played(&mut voices, 10), [0.5; 12]);
    }

    #[test]
    fn after_a_seek_only_the_sound_from_the_new_position_is_heard() {
        let mut voices = Voices::new(&[1.0]);
        voices.push(0, 0, &[0.9; 20]);
        voices.seek(100);
        voices.push(0, 98, &[0.9, 0.9, 0.9, 0.9, 0.25, 0.25]);
        assert_eq!(played(&mut voices, 4), [0.25, 0.25]);
        assert_eq!(voices.position(), 101);
    }

    #[test]
    fn a_muted_track_fades_out_without_a_step() {
        let mut voices = Voices::new(&[1.0]);
        voices.push(0, 0, &vec![1.0; RATE as usize / 2 * CHANNELS]);
        played(&mut voices, 10);
        voices.set_gains(&[0.0]);
        let heard = played(&mut voices, RATE as usize / 4);
        let steepest = heard
            .chunks_exact(CHANNELS)
            .map(|frame| frame[0])
            .collect::<Vec<_>>()
            .windows(2)
            .map(|pair| (pair[0] - pair[1]).abs())
            .fold(0.0, f32::max);
        assert!(heard[0] > 0.99, "{}", heard[0]);
        assert!(steepest < 0.002, "{steepest}");
        assert_eq!(heard.last(), Some(&0.0));
    }

    #[test]
    fn a_track_muted_during_a_seek_is_silent_at_once() {
        let mut voices = Voices::new(&[1.0]);
        voices.set_gains(&[0.0]);
        voices.seek(0);
        voices.push(0, 0, &[1.0; 4]);
        assert_eq!(played(&mut voices, 2), [0.0; 4]);
    }
}

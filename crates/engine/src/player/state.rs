use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use parking_lot::{Condvar, Mutex, MutexGuard};
use rsmpeg::avcodec::AVPacket;
use rsmpeg::ffi;

use super::reader::VideoStream;
use super::voices::{MOST_SOUND_AHEAD, RATE, Voices};
use crate::clock::Hns;
use crate::decode::seconds;
use crate::error::EngineError;

const START_FRAMES: usize = RATE as usize / 10;
const SOUND_AHEAD: usize = RATE as usize / 2;
const IMAGES_AHEAD: usize = 8;
const MAX_WAITING_BYTES: usize = 96 * 1024 * 1024;

#[derive(Debug)]
pub enum Event {
    Opened {
        duration_secs: f64,
        readable_tracks: Vec<bool>,
    },
    Shown {
        at_secs: f64,
    },
    Unreadable {
        at_secs: f64,
    },
    TrackTooLate {
        track: usize,
    },
    Audible(bool),
    Ended {
        incomplete: bool,
    },
    Failed(EngineError),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub shown: u64,
    pub skipped: u64,
    pub unreadable: u64,
    pub unreadable_sounds: u64,
    pub file_waits: u64,
    pub on_graphics_card: bool,
    pub outputs_opened: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Clock {
    pub(super) secs: f64,
    pub(super) at: Hns,
    pub(super) limit: f64,
    pub(super) running: bool,
}

impl Clock {
    pub(super) fn stopped(secs: f64) -> Self {
        Self {
            secs,
            limit: secs,
            ..Self::default()
        }
    }

    pub(super) fn position(&self, now: Hns) -> f64 {
        if self.running {
            let elapsed = (now - self.at).as_secs_f64().max(0.0);
            (self.secs + elapsed).min(self.limit)
        } else {
            self.secs
        }
    }
}

pub(super) struct State {
    pub(super) generation: u64,
    pub(super) playing: bool,
    pub(super) primed: bool,
    pub(super) ended: bool,
    pub(super) closing: bool,
    pub(super) failed: bool,
    pub(super) duration: f64,
    pub(super) stats: Stats,
    pub(super) redraw: bool,
    pub(super) gains: Vec<f32>,
    pub(super) voices: Voices,
    pub(super) video: Option<VideoStream>,
    pub(super) packets: VecDeque<AVPacket>,
    pub(super) waiting_bytes: usize,
    pub(super) read_all: bool,
    pub(super) incomplete: bool,
    pub(super) clock: Clock,
}

impl State {
    pub(super) fn new(gains: &[f32], start: f64) -> Self {
        let mut state = Self {
            generation: 0,
            playing: false,
            primed: false,
            ended: false,
            closing: false,
            failed: false,
            duration: f64::INFINITY,
            stats: Stats::default(),
            redraw: false,
            gains: bounded(gains),
            voices: Voices::new(&[]),
            video: None,
            packets: VecDeque::new(),
            waiting_bytes: 0,
            read_all: false,
            incomplete: false,
            clock: Clock::default(),
        };
        state.seek(start);
        state
    }

    pub(super) fn opened(&mut self, video: VideoStream, tracks: usize, duration: f64) {
        self.gains.resize(tracks, 0.0);
        let position = self.voices.position();
        self.voices = Voices::new(&self.gains);
        self.voices.seek(position);
        self.video = Some(video);
        if duration > 0.0 {
            self.duration = duration;
        }
        if self.clock.secs > self.duration {
            self.seek(self.duration);
        }
    }

    pub(super) fn concerns(&self, generation: u64) -> bool {
        !self.over() && self.generation == generation
    }

    pub(super) fn over(&self) -> bool {
        self.closing || self.failed
    }

    pub(super) fn seek(&mut self, secs: f64) {
        let secs = secs.max(0.0).min(self.duration);
        self.generation += 1;
        self.primed = false;
        self.ended = false;
        self.read_all = false;
        self.incomplete = false;
        self.packets.clear();
        self.waiting_bytes = 0;
        self.voices.seek(frame_at(secs));
        self.clock = Clock::stopped(secs);
    }

    pub(super) fn set_gains(&mut self, gains: &[f32]) {
        let tracks = self.gains.len();
        self.gains = bounded(gains);
        if self.video.is_some() {
            self.gains.resize(tracks, 0.0);
        }
        self.voices.set_gains(&self.gains);
    }

    pub(super) fn wants_reading(&self) -> bool {
        let sound = self.voices.buffered();
        let images_may_come = !self.primed || sound < MOST_SOUND_AHEAD;
        !self.read_all
            && self.waiting_bytes < MAX_WAITING_BYTES
            && (sound < SOUND_AHEAD || (self.packets.len() < IMAGES_AHEAD && images_may_come))
    }

    pub(super) fn sound_ready(&self) -> bool {
        self.read_all || self.voices.buffered() >= START_FRAMES
    }

    pub(super) fn starved(&self) -> bool {
        self.playing
            && self.primed
            && self.waiting_bytes >= MAX_WAITING_BYTES
            && !self.sound_ready()
    }

    pub(super) fn leave_late_tracks(&mut self) -> bool {
        self.voices.leave_behind(START_FRAMES)
    }

    pub(super) fn push_packet(&mut self, packet: AVPacket) {
        self.waiting_bytes += packet.size.max(0) as usize;
        self.packets.push_back(packet);
    }

    pub(super) fn skip_to_keyframe(&mut self, now: f64) -> bool {
        let Some(base) = self.video.as_ref().map(|video| video.time_base) else {
            return false;
        };
        let due = |packet: &AVPacket| {
            packet.flags & ffi::AV_PKT_FLAG_KEY as i32 != 0 && seconds(packet.pts, base) <= now
        };
        let late = self.packets.iter().rposition(due).unwrap_or(0);
        for _ in 0..late {
            self.pop_packet();
        }
        self.stats.skipped += late as u64;
        late > 0
    }

    pub(super) fn pop_packet(&mut self) -> Option<AVPacket> {
        let packet = self.packets.pop_front()?;
        self.waiting_bytes -= packet.size.max(0) as usize;
        Some(packet)
    }
}

fn bounded(gains: &[f32]) -> Vec<f32> {
    let safe = |gain: &f32| {
        if gain.is_nan() {
            0.0
        } else {
            gain.clamp(0.0, 1.0)
        }
    };
    gains.iter().map(safe).collect()
}

pub(super) struct Shared {
    clip: PathBuf,
    state: Mutex<State>,
    changed: Condvar,
    on_event: Box<dyn Fn(Event) + Send + Sync>,
}

impl Shared {
    pub(super) fn new(
        clip: &Path,
        state: State,
        on_event: Box<dyn Fn(Event) + Send + Sync>,
    ) -> Self {
        Self {
            clip: clip.to_path_buf(),
            state: Mutex::new(state),
            changed: Condvar::new(),
            on_event,
        }
    }

    pub(super) fn clip(&self) -> &Path {
        &self.clip
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock()
    }

    pub(super) fn update<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let result = change(&mut self.lock());
        self.notify();
        result
    }

    pub(super) fn notify(&self) {
        self.changed.notify_all();
    }

    pub(super) fn wait(&self, state: &mut MutexGuard<'_, State>) {
        self.changed.wait(state);
    }

    pub(super) fn emit(&self, event: Event) {
        (self.on_event)(event);
    }

    pub(super) fn fail(&self, error: EngineError) {
        self.stop_with(error, |state| !state.over());
    }

    pub(super) fn fail_during(&self, generation: u64, error: EngineError) {
        self.stop_with(error, |state| state.concerns(generation));
    }

    fn stop_with(&self, error: EngineError, concerned: impl FnOnce(&State) -> bool) {
        let position = self.update(|state| {
            if !concerned(state) {
                return None;
            }
            let position = state.clock.position(Hns::now());
            state.clock = Clock::stopped(position);
            state.playing = false;
            state.failed = true;
            Some(position)
        });
        let Some(position) = position else {
            tracing::debug!(%error, "erreur dépassée, ignorée");
            return;
        };
        let error = playback_error(error);
        tracing::error!(position, %error, "lecture arrêtée");
        self.emit(Event::Failed(error));
    }
}

pub(super) fn playback_error(error: EngineError) -> EngineError {
    match error {
        EngineError::Encoder(detail)
        | EngineError::Capture(detail)
        | EngineError::Audio(detail) => EngineError::PlaybackScreenLost(detail),
        other => other,
    }
}

pub(super) fn frame_at(secs: f64) -> i64 {
    (secs * f64::from(RATE)).round() as i64
}

pub(super) fn secs_at(frame: i64) -> f64 {
    frame as f64 / f64::from(RATE)
}

#[cfg(test)]
mod tests {
    use rsmpeg::avcodec::AVCodecParameters;
    use rsmpeg::avutil::ra;

    use super::*;

    #[test]
    fn the_clock_follows_the_sound_and_stops_at_what_was_written() {
        let clock = Clock {
            secs: 2.0,
            at: Hns::from_millis(100),
            limit: 2.04,
            running: true,
        };
        assert_eq!(clock.position(Hns::from_millis(90)), 2.0);
        assert!((clock.position(Hns::from_millis(110)) - 2.01).abs() < 1e-9);
        assert_eq!(clock.position(Hns::from_millis(900)), 2.04);
        assert_eq!(Clock::stopped(3.0).position(Hns::from_millis(900)), 3.0);
    }

    #[test]
    fn reading_stops_once_enough_is_waiting_and_starts_again_after_a_seek() {
        let mut state = State::new(&[], 0.0);
        for _ in 0..IMAGES_AHEAD {
            state.push_packet(AVPacket::new());
        }
        assert!(state.wants_reading());
        state.voices.reach(SOUND_AHEAD as i64);
        assert!(!state.wants_reading());
        state.seek(10.0);
        assert!(state.wants_reading());
        assert!(state.packets.is_empty());
        state.waiting_bytes = MAX_WAITING_BYTES;
        assert!(!state.wants_reading());
    }

    #[test]
    fn a_sound_dated_too_late_does_not_stop_the_reading() {
        let mut state = State::new(&[1.0], 0.0);
        state.opened(video(), 1, 60.0);
        state.primed = true;
        state.voices.push(0, 0, &[0.5; 600]);
        assert_eq!(state.voices.buffered(), 300);
        state.voices.push(0, 30 * i64::from(RATE), &[0.5; 600]);
        assert!(state.wants_reading());
    }

    #[test]
    fn sound_that_goes_on_after_the_last_image_is_not_read_at_once() {
        let mut state = State::new(&[], 0.0);
        state.voices.reach(MOST_SOUND_AHEAD as i64);
        assert!(state.wants_reading());
        state.primed = true;
        assert!(!state.wants_reading());
        state.voices.read(&mut [0.0; 2]);
        assert!(state.wants_reading());
    }

    fn video() -> VideoStream {
        VideoStream {
            parameters: AVCodecParameters::new(),
            time_base: ra(1, 30),
        }
    }

    #[test]
    fn a_clip_of_unknown_length_can_still_be_searched() {
        let mut state = State::new(&[], 0.0);
        state.opened(video(), 1, 0.0);
        state.seek(3.0);
        assert_eq!(state.clock.secs, 3.0);
    }

    #[test]
    fn a_track_without_a_chosen_gain_stays_silent() {
        let mut state = State::new(&[0.5], 1.0);
        state.opened(video(), 3, 5.0);
        assert_eq!(state.gains, [0.5, 0.0, 0.0]);
        assert_eq!(state.voices.position(), frame_at(1.0));
        state.set_gains(&[1.0, 0.25]);
        assert_eq!(state.gains, [1.0, 0.25, 0.0]);
    }

    #[test]
    fn gains_chosen_before_the_tracks_are_known_are_kept() {
        let mut state = State::new(&[], 0.0);
        state.set_gains(&[0.1, f32::NAN, 7.0, -1.0, 0.5]);
        state.opened(video(), 4, 5.0);
        assert_eq!(state.gains, [0.1, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn the_size_of_the_waiting_images_is_counted_both_ways() {
        let mut state = State::new(&[], 0.0);
        for size in [100, 250] {
            let mut packet = AVPacket::new();
            // SAFETY: the packet is valid and empty.
            let status = unsafe { ffi::av_new_packet(packet.as_mut_ptr(), size) };
            assert_eq!(status, 0);
            state.push_packet(packet);
        }
        assert_eq!(state.waiting_bytes, 350);
        while state.pop_packet().is_some() {}
        assert_eq!(state.waiting_bytes, 0);
    }

    #[test]
    fn a_failure_from_before_a_seek_changes_nothing() {
        let silent = Box::new(|event| panic!("{event:?}"));
        let shared = Shared::new(Path::new("clip.mp4"), State::new(&[], 0.0), silent);
        let generation = shared.lock().generation;
        shared.update(|state| state.seek(1.0));
        shared.fail_during(generation, EngineError::Read("ancienne".into()));
        assert!(!shared.lock().over());
    }
}

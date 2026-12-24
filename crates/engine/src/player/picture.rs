use std::time::Duration;

use parking_lot::MutexGuard;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use super::backlog::Backlog;
use super::damage::Damage;
use super::decoder::VideoDecoder;
use super::images::Images;
use super::painter::Painter;
use super::reader::VideoStream;
use super::screen::Screen;
use super::state::{Event, Shared, State, playback_error};
use crate::clock::Hns;
use crate::decode::Readable;
use crate::encode::{Size, frame_texture};
use crate::error::{EngineError, Result};

const LONGEST_NAP: Duration = Duration::from_millis(5);
const MOST_AWAY_SECS: f64 = 5.0;
const MOST_LATE_SECS: f64 = 1.0;

pub(super) struct Stage {
    pub(super) device: ID3D11Device,
    pub(super) hardware: bool,
    pub(super) screen: Box<dyn Screen>,
}

enum Step {
    Close,
    Restart(u64),
    CatchUp,
    Show,
    Decode(AVPacket),
    Drain,
    Nap(Duration),
    Idle,
    Unblock,
    Stuck,
}

fn next<T>(state: &mut State, generation: u64, images: &mut Images<T>) -> Step {
    if state.over() {
        return Step::Close;
    }
    if state.generation != generation {
        return Step::Restart(state.generation);
    }
    if std::mem::take(&mut state.redraw) && images.show_again() {
        return Step::Show;
    }
    let now = state.clock.position(Hns::now());
    let skipped = images.advance(now);
    if state.primed {
        state.stats.skipped += skipped;
    }
    // Showing an image can last longer than the image: a later one may already be due.
    let frozen = state.primed && state.clock.running && images.overdue();
    if images.unseen().is_some() && (images.settled() || frozen) {
        return Step::Show;
    }
    if images.wants_more() {
        if state.primed && images.late_by(now) > MOST_LATE_SECS && state.skip_to_keyframe(now) {
            return Step::CatchUp;
        }
        if let Some(packet) = state.pop_packet() {
            return Step::Decode(packet);
        }
        if state.read_all {
            return Step::Drain;
        }
        let nothing_more = !state.clock.running && !state.wants_reading();
        if state.primed && nothing_more && images.unseen().is_some() {
            return Step::Show;
        }
    }
    if state.starved() && now >= state.clock.limit {
        return if state.leave_late_tracks() {
            Step::Unblock
        } else {
            Step::Stuck
        };
    }
    if !state.clock.running {
        return Step::Idle;
    }
    let until_next = images.next_at().map_or(LONGEST_NAP, |at| {
        Duration::from_secs_f64((at - now).max(0.0))
    });
    Step::Nap(until_next.min(LONGEST_NAP))
}

struct Projector<'a> {
    shared: &'a Shared,
    stage: Stage,
    decoder: VideoDecoder,
    painter: Painter,
    backlog: Backlog,
    images: Images<AVFrame>,
    generation: u64,
    damage: Damage,
    decoded_secs: Option<f64>,
}

pub(super) fn run(shared: &Shared, stage: impl FnOnce(Size) -> Result<Stage>) {
    if let Err(error) = project(shared, stage) {
        shared.fail(error);
    }
}

fn opened_video(shared: &Shared) -> Option<VideoStream> {
    let mut state = shared.lock();
    loop {
        if state.over() {
            return None;
        }
        if let Some(video) = &state.video {
            return Some(video.clone());
        }
        shared.wait(&mut state);
    }
}

fn project(shared: &Shared, stage: impl FnOnce(Size) -> Result<Stage>) -> Result<()> {
    let Some(video) = opened_video(shared) else {
        return Ok(());
    };
    let stage = stage(video.size())?;
    let mut projector = Projector {
        shared,
        decoder: VideoDecoder::open(&video, stage.hardware.then_some(&stage.device))?,
        painter: Painter::new(&stage.device)?,
        backlog: Backlog::new(&stage.device)?,
        stage,
        images: Images::default(),
        generation: 0,
        damage: Damage::default(),
        decoded_secs: None,
    };
    loop {
        let step = projector.step(&mut shared.lock());
        match step {
            Step::Close => {
                projector.leave_damage();
                return Ok(());
            }
            Step::Restart(generation) => {
                projector.decoder.flush();
                projector.images = Images::default();
                projector.generation = generation;
                projector.leave_damage();
                projector.decoded_secs = None;
            }
            Step::CatchUp => {
                tracing::debug!("décodage trop lent, reprise à l'image clé suivante");
                shared.notify();
                projector.decoder.flush();
                projector.images = Images::default();
            }
            Step::Show => projector.show()?,
            Step::Decode(packet) => {
                shared.notify();
                projector.decode(&packet)?;
            }
            Step::Drain => projector.drain()?,
            Step::Nap(time) => std::thread::sleep(time),
            Step::Idle => {}
            Step::Unblock => shared.notify(),
            Step::Stuck => {
                let error = "images et son trop éloignés dans le fichier";
                shared.fail_during(projector.generation, EngineError::ClipDamaged(error));
            }
        }
    }
}

impl Projector<'_> {
    fn step(&mut self, state: &mut MutexGuard<'_, State>) -> Step {
        loop {
            match next(state, self.generation, &mut self.images) {
                Step::Idle => self.shared.wait(state),
                step => return step,
            }
        }
    }

    fn decode(&mut self, packet: &AVPacket) -> Result<()> {
        let readable = self.decoder.decode(Some(packet))?;
        self.decoded_secs = self.decoder.decoded_at(packet).or(self.decoded_secs);
        self.receive(readable, self.decoder.sent_at(packet))
    }

    fn receive(&mut self, readable: Readable, at_secs: Option<f64>) -> Result<()> {
        let (misdated, frames): (Vec<_>, Vec<_>) = readable
            .frames
            .into_iter()
            .partition(|frame| self.misdated(frame));
        let lost = misdated.first().map(|frame| {
            let dated_secs = self.decoder.at(frame);
            EngineError::Read(format!(
                "image datée de {dated_secs:.3} s, après son paquet"
            ))
        });
        if !frames.is_empty()
            && let Some(images) = self.damage.readable(frames.len())
        {
            tracing::warn!(images, "fin de la partie illisible");
        }
        if let Some(error) = readable.error.map(playback_error).or(lost) {
            self.note(&error, at_secs);
        }
        self.keep(frames)
    }

    fn misdated(&self, frame: &AVFrame) -> bool {
        self.decoded_secs
            .is_some_and(|decoded| self.decoder.at(frame) - decoded > MOST_AWAY_SECS)
    }

    fn leave_damage(&mut self) {
        if let Some(images) = self.damage.forget() {
            tracing::info!(images, "partie illisible quittée");
        }
    }

    fn note(&mut self, error: &EngineError, at_secs: Option<f64>) {
        self.shared.lock().stats.unreadable += 1;
        if self.damage.unreadable(self.decoded_secs.or(at_secs)) {
            tracing::warn!(%error, at_secs, "images illisibles, passées");
        }
        if self.damage.too_long() {
            let on_graphics_card = self.shared.lock().stats.on_graphics_card;
            tracing::warn!(%error, at_secs, on_graphics_card, "dernière image illisible");
            let error = EngineError::ClipDamaged("trop d'images illisibles de suite");
            self.shared.fail_during(self.generation, error);
        }
    }

    fn drain(&mut self) -> Result<()> {
        let readable = self.decoder.decode(None)?;
        self.receive(readable, None)?;
        if let Some(images) = self.damage.forget() {
            tracing::warn!(images, "partie illisible jusqu'à la fin du clip");
        }
        self.images.end();
        if self.images.is_empty() {
            self.do_without_image();
        }
        Ok(())
    }

    fn do_without_image(&self) {
        let (never_shown, kept) = self.shared.update(|state| {
            let kept = state.stats.shown > 0 && state.concerns(self.generation) && !state.primed;
            state.primed |= kept;
            (state.stats.shown == 0, kept.then_some(state.clock.secs))
        });
        if never_shown {
            let error = EngineError::ClipDamaged("aucune image lisible à cet endroit");
            self.shared.fail_during(self.generation, error);
        } else if let Some(at_secs) = kept {
            tracing::warn!(
                at_secs,
                "aucune image lisible ici, la précédente reste affichée"
            );
            self.shared.emit(Event::Unreadable { at_secs });
        }
    }

    fn keep(&mut self, frames: Vec<AVFrame>) -> Result<()> {
        for frame in frames {
            let at_secs = self.decoder.at(&frame);
            if frame.format == ffi::AV_PIX_FMT_D3D11
                && let Some((texture, slice)) = frame_texture(&frame)
            {
                self.backlog.hold(texture, slice)?;
            }
            self.images.push(at_secs, frame);
        }
        Ok(())
    }

    fn show(&mut self) -> Result<()> {
        let Some((at_secs, frame)) = self.images.unseen() else {
            return Ok(());
        };
        let at_secs = *at_secs;
        let target = self.stage.screen.target()?;
        self.painter.paint(frame, &target)?;
        drop(target);
        self.stage.screen.present()?;
        let on_graphics_card = frame.format == ffi::AV_PIX_FMT_D3D11;
        self.images.mark_shown();
        let first = self.shared.update(|state| {
            state.stats.shown += 1;
            state.stats.on_graphics_card = on_graphics_card;
            state.concerns(self.generation) && !std::mem::replace(&mut state.primed, true)
        });
        if first {
            self.shared.emit(Event::Shown { at_secs });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::voices::{RATE, Voices};

    fn paused_at(secs: f64) -> State {
        State::new(&[], secs)
    }

    #[test]
    fn a_seek_decodes_up_to_the_position_before_showing_anything() {
        let mut state = paused_at(1.0);
        let mut images = Images::default();
        state.push_packet(AVPacket::new());
        assert!(matches!(next(&mut state, 0, &mut images), Step::Restart(1)));
        images.push(0.5, ());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Decode(_)));
        images.push(0.9, ());
        images.push(1.1, ());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Show));
        assert_eq!(images.unseen().map(|(at, ())| *at), Some(0.9));
    }

    #[test]
    fn a_seek_past_the_last_image_shows_the_last_image() {
        let mut state = paused_at(9.0);
        let mut images = Images::default();
        images.push(1.0, ());
        state.read_all = true;
        assert!(matches!(next(&mut state, 1, &mut images), Step::Drain));
        images.end();
        assert!(matches!(next(&mut state, 1, &mut images), Step::Show));
    }

    #[test]
    fn a_paused_image_is_drawn_again_only_on_demand() {
        let mut state = paused_at(0.0);
        state.primed = true;
        let mut images = Images::default();
        images.push(0.0, ());
        images.mark_shown();
        assert!(matches!(next(&mut state, 1, &mut images), Step::Idle));
        state.redraw = true;
        assert!(matches!(next(&mut state, 1, &mut images), Step::Show));
        assert!(!state.redraw);
    }

    #[test]
    fn during_playback_the_image_of_the_moment_is_shown_then_the_thread_rests() {
        let mut state = paused_at(0.0);
        state.primed = true;
        state.clock = crate::player::state::Clock {
            secs: 0.45,
            at: Hns::now(),
            limit: 0.45,
            running: true,
        };
        let mut images = Images::default();
        images.push(0.0, ());
        images.mark_shown();
        for at in [0.2, 0.4, 0.6] {
            images.push(at, ());
        }
        assert!(matches!(next(&mut state, 1, &mut images), Step::Show));
        assert_eq!(images.unseen().map(|(at, ())| *at), Some(0.4));
        assert_eq!(state.stats.skipped, 1);
        images.mark_shown();
        match next(&mut state, 1, &mut images) {
            Step::Nap(time) => assert_eq!(time, LONGEST_NAP),
            _ => panic!("the thread should rest"),
        }
    }

    #[test]
    fn after_a_pause_only_the_image_of_the_position_is_shown() {
        let mut state = paused_at(1.0);
        state.primed = true;
        let mut images = Images::default();
        images.push(0.0, ());
        images.mark_shown();
        images.push(0.4, ());
        state.push_packet(AVPacket::new());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Decode(_)));
        images.push(0.8, ());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Idle));
        images.push(1.2, ());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Show));
        assert_eq!(images.unseen().map(|(at, ())| *at), Some(0.8));
    }

    #[test]
    fn a_paused_image_is_shown_even_if_no_other_can_be_read() {
        let mut state = paused_at(1.0);
        state.primed = true;
        let mut images = Images::default();
        images.push(0.8, ());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Idle));
        state.waiting_bytes = usize::MAX;
        assert!(matches!(next(&mut state, 1, &mut images), Step::Show));
    }

    #[test]
    fn images_that_fall_far_behind_start_again_from_the_last_keyframe_due() {
        let mut state = playing_at(5.0);
        state.video = Some(VideoStream {
            parameters: rsmpeg::avcodec::AVCodecParameters::new(),
            time_base: rsmpeg::avutil::ra(1, 10),
        });
        let mut images = Images::default();
        images.push(3.9, ());
        images.mark_shown();
        for (pts, key) in [(40, false), (42, true), (48, true), (49, false), (52, true)] {
            let mut packet = AVPacket::new();
            packet.set_pts(pts);
            packet.set_flags(if key { ffi::AV_PKT_FLAG_KEY as i32 } else { 0 });
            state.push_packet(packet);
        }
        assert!(matches!(next(&mut state, 1, &mut images), Step::CatchUp));
        assert_eq!(state.packets.front().map(|packet| packet.pts), Some(48));
        assert_eq!(state.stats.skipped, 2);
        assert!(matches!(next(&mut state, 1, &mut images), Step::Decode(_)));
        assert!(matches!(next(&mut state, 1, &mut images), Step::Decode(_)));
    }

    fn playing_at(secs: f64) -> State {
        let mut state = paused_at(secs);
        state.primed = true;
        state.playing = true;
        state.clock = crate::player::state::Clock {
            secs,
            at: Hns::now(),
            limit: secs,
            running: true,
        };
        state
    }

    #[test]
    fn a_late_image_waits_for_the_next_one_unless_the_screen_has_frozen() {
        let mut state = playing_at(1.0);
        let mut images = Images::default();
        images.push(0.0, ());
        images.mark_shown();
        images.push(0.5, ());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Nap(_)));
        state.push_packet(AVPacket::new());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Decode(_)));
        std::thread::sleep(Duration::from_millis(110));
        assert!(matches!(next(&mut state, 1, &mut images), Step::Show));
    }

    #[test]
    fn a_track_that_stays_behind_is_left_once_no_more_can_be_read() {
        let mut state = playing_at(0.0);
        state.voices = Voices::new(&[1.0, 1.0]);
        state.voices.push(0, 0, &[0.5; RATE as usize]);
        state.clock = crate::player::state::Clock::stopped(0.0);
        let mut images = Images::default();
        images.push(0.0, ());
        images.mark_shown();
        for at in [1.0, 2.0, 3.0] {
            images.push(at, ());
        }
        assert!(matches!(next(&mut state, 1, &mut images), Step::Idle));
        state.waiting_bytes = usize::MAX;
        assert!(!state.sound_ready());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Unblock));
        assert!(state.sound_ready());
        assert!(matches!(next(&mut state, 1, &mut images), Step::Idle));
    }

    #[test]
    fn playback_that_nothing_can_move_forward_is_stuck() {
        let mut state = playing_at(1.0);
        let mut images = Images::default();
        images.push(1.0, ());
        images.mark_shown();
        for at in [40.0, 41.0, 42.0] {
            images.push(at, ());
        }
        assert!(matches!(next(&mut state, 1, &mut images), Step::Nap(_)));
        state.waiting_bytes = usize::MAX;
        assert!(matches!(next(&mut state, 1, &mut images), Step::Stuck));
        state.clock.limit = 2.0;
        assert!(matches!(next(&mut state, 1, &mut images), Step::Nap(_)));
        state.clock = crate::player::state::Clock::stopped(1.0);
        assert!(matches!(next(&mut state, 1, &mut images), Step::Stuck));
        state.playing = false;
        assert!(matches!(next(&mut state, 1, &mut images), Step::Idle));
        state.playing = true;
        assert!(matches!(next(&mut state, 1, &mut images), Step::Stuck));
        state.voices.reach(crate::player::state::frame_at(2.0));
        assert!(matches!(next(&mut state, 1, &mut images), Step::Idle));
    }
}

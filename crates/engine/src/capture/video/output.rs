use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use crossbeam_channel::Receiver;
use rsmpeg::avcodec::AVPacket;

use super::{VideoCaptureStats, VideoStream};
use crate::error::{EngineError, Result};
use crate::events::EngineEvent;

pub(super) type EncoderThread = JoinHandle<Result<VideoCaptureStats>>;

// Its packets have stopped: the thread is over, or about to be.
pub(super) fn why_it_ended(thread: &mut Option<EncoderThread>) -> EngineError {
    let ended = match thread.take().map(JoinHandle::join) {
        Some(Ok(Err(error))) => error,
        Some(Err(_)) => EngineError::VideoEncoderStopped,
        Some(Ok(Ok(_))) | None => return EngineError::VideoCaptureStopped,
    };
    tracing::error!(error = %ended, "video encoding ended");
    match ended {
        EngineError::Encoder(_) | EngineError::VideoEncoderStopped => {
            EngineError::VideoEncoderStopped
        }
        EngineError::CapturedWindowClosed => EngineError::CapturedWindowClosed,
        _ => EngineError::VideoCaptureStopped,
    }
}

pub struct VideoOutput {
    pub(super) stream: VideoStream,
    pub(super) packets: Receiver<AVPacket>,
    pub(super) alerts: Receiver<EngineEvent>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) thread: Option<EncoderThread>,
}

impl VideoOutput {
    pub fn stream(&self) -> &VideoStream {
        &self.stream
    }

    pub fn packets(&self) -> &Receiver<AVPacket> {
        &self.packets
    }

    pub fn alerts(&self) -> &Receiver<EngineEvent> {
        &self.alerts
    }

    pub fn stop(mut self) -> Result<VideoCaptureStats> {
        self.shutdown()
    }

    pub(crate) fn why_it_ended(&mut self) -> EngineError {
        why_it_ended(&mut self.thread)
    }

    pub(super) fn shutdown(&mut self) -> Result<VideoCaptureStats> {
        self.stop.store(true, Ordering::Relaxed);
        match self.thread.take() {
            Some(thread) => thread
                .join()
                .map_err(|_| EngineError::Encoder("the second encoding thread panicked".into()))?,
            None => Ok(VideoCaptureStats::default()),
        }
    }
}

impl std::fmt::Debug for VideoOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoOutput")
            .field("stream", &self.stream)
            .finish_non_exhaustive()
    }
}

impl Drop for VideoOutput {
    fn drop(&mut self) {
        if self.thread.is_some()
            && let Err(error) = self.shutdown()
        {
            tracing::warn!(%error, "second video output ending");
        }
    }
}

#[cfg(test)]
mod tests {
    use windows_capture::monitor::Monitor;
    use windows_capture::window::Window;

    use super::super::Shared;
    use super::*;
    use crate::capture::targets::ResolvedTarget;

    #[test]
    fn an_encoder_that_fails_is_not_mistaken_for_a_lost_source() {
        let ended = |run: fn() -> Result<VideoCaptureStats>| {
            why_it_ended(&mut Some(std::thread::spawn(run)))
        };
        let encoder = [
            ended(|| Err(EngineError::Encoder("device removed".into()))),
            ended(|| panic!("the encoder thread")),
        ];
        for reason in encoder {
            assert_eq!(reason.localized().code, "video_encoder_stopped");
        }
        let closed = ended(|| Err(EngineError::CapturedWindowClosed));
        assert_eq!(closed.localized().code, "captured_window_closed");
        let source = [
            ended(|| Err(EngineError::Capture("lost".into()))),
            ended(|| Ok(VideoCaptureStats::default())),
            why_it_ended(&mut None),
        ];
        for reason in source {
            assert_eq!(reason.localized().code, "video_capture_stopped");
        }
    }

    #[test]
    fn only_a_window_that_goes_away_is_a_closed_window() {
        let closed = |target| {
            let shared = Shared::of(&target);
            shared.closed.store(true, Ordering::Relaxed);
            let reason = shared.why_it_closed().expect("closed");
            why_it_ended(&mut Some(std::thread::spawn(|| Err(reason))))
        };
        let nothing = std::ptr::null_mut();
        let window = ResolvedTarget::Window(Window::from_raw_hwnd(nothing));
        let screen = ResolvedTarget::Monitor(Monitor::from_raw_hmonitor(nothing));
        assert_eq!(closed(window).localized().code, "captured_window_closed");
        assert_eq!(closed(screen).localized().code, "video_capture_stopped");
        assert!(Shared::default().why_it_closed().is_none());
        let lost = Shared::of(&window);
        lost.broken.store(true, Ordering::Relaxed);
        for closed in [false, true] {
            lost.closed.store(closed, Ordering::Relaxed);
            let reason = lost.why_it_closed().expect("an image was lost");
            assert_eq!(reason.localized().code, "video_capture_stopped");
        }
    }
}

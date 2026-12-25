use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::ID3D11Multithread;
use windows::core::Interface;
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use super::targets::{ResolvedTarget, resolve_target};
use super::video::keep_mta_alive;
use crate::config::CaptureTarget;
use crate::encode::{Shrinker, Size, encode_jpeg};
use crate::error::{EngineError, Result};

pub const PREVIEW_BOX: Size = Size::new(384, 216);
const PREVIEW_INTERVAL: Duration = Duration::from_millis(900);

#[derive(Debug)]
pub enum PreviewEvent {
    Picture(Vec<u8>),
    // The source goes on, without a picture that can be shown.
    Unreadable,
    // The window was closed or the screen unplugged: nothing comes any more.
    Closed,
}

pub type PreviewSink = Box<dyn FnMut(PreviewEvent) + Send>;

pub struct PreviewCapture {
    control: Option<CaptureControl<PreviewHandler, EngineError>>,
}

impl PreviewCapture {
    pub fn start(target: &CaptureTarget, sink: PreviewSink) -> Result<Self> {
        keep_mta_alive();
        let control = match resolve_target(target)? {
            ResolvedTarget::Monitor(monitor) => {
                PreviewHandler::start_free_threaded(preview_settings(monitor, sink))
            }
            ResolvedTarget::Window(window) => {
                PreviewHandler::start_free_threaded(preview_settings(window, sink))
            }
        }
        .map_err(|error| EngineError::Capture(error.to_string()))?;
        Ok(Self {
            control: Some(control),
        })
    }
}

impl std::fmt::Debug for PreviewCapture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PreviewCapture")
            .field("running", &self.control.is_some())
            .finish()
    }
}

impl Drop for PreviewCapture {
    fn drop(&mut self) {
        if let Some(control) = self.control.take()
            && let Err(error) = control.stop()
        {
            tracing::debug!(%error, "preview already stopped");
        }
    }
}

pub fn preview_size(input: Size) -> Size {
    let scale = f64::min(
        PREVIEW_BOX.width as f64 / input.width.max(1) as f64,
        PREVIEW_BOX.height as f64 / input.height.max(1) as f64,
    )
    .min(1.0);
    let even = |value: u32| ((f64::from(value) * scale / 2.0).round() as u32).max(1) * 2;
    Size::new(even(input.width), even(input.height))
}

fn preview_settings<T: TryInto<GraphicsCaptureItemType>>(
    item: T,
    sink: PreviewSink,
) -> Settings<PreviewSink, T> {
    Settings::new(
        item,
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Custom(PREVIEW_INTERVAL),
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        sink,
    )
}

struct PreviewHandler {
    sink: PreviewSink,
    shrinker: Option<Shrinker>,
    last: Option<Instant>,
    failed: bool,
}

impl GraphicsCaptureApiHandler for PreviewHandler {
    type Flags = PreviewSink;
    type Error = EngineError;

    fn new(context: Context<Self::Flags>) -> Result<Self> {
        let multithread: ID3D11Multithread = context
            .device
            .cast()
            .map_err(|error| EngineError::Capture(error.message()))?;
        // SAFETY: plain COM call on a valid interface, before any concurrent use of the context.
        let _was_protected = unsafe { multithread.SetMultithreadProtected(true) };
        Ok(Self {
            sink: context.flags,
            shrinker: None,
            last: None,
            failed: false,
        })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _: InternalCaptureControl) -> Result<()> {
        if self
            .last
            .is_some_and(|last| last.elapsed() < PREVIEW_INTERVAL)
        {
            return Ok(());
        }
        self.last = Some(Instant::now());
        let told = match self.snapshot(frame) {
            Ok(jpeg) => PreviewEvent::Picture(jpeg),
            Err(error) => {
                if std::mem::replace(&mut self.failed, true) {
                    tracing::debug!(%error, "preview not produced");
                } else {
                    tracing::warn!(%error, "preview not produced");
                }
                PreviewEvent::Unreadable
            }
        };
        (self.sink)(told);
        Ok(())
    }

    fn on_closed(&mut self) -> Result<()> {
        (self.sink)(PreviewEvent::Closed);
        Ok(())
    }
}

impl PreviewHandler {
    fn snapshot(&mut self, frame: &mut Frame) -> Result<Vec<u8>> {
        let input = Size::new(frame.width(), frame.height());
        let output = preview_size(input);
        if self
            .shrinker
            .as_ref()
            .is_none_or(|shrinker| shrinker.input() != input)
        {
            self.shrinker = Some(Shrinker::new(frame.device(), input, output)?);
        }
        let Some(shrinker) = self.shrinker.as_ref() else {
            return Err(EngineError::Capture("preview without downscaling".into()));
        };
        encode_jpeg(
            &shrinker.shrink(frame.as_raw_texture())?,
            output.width as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_fits_the_box_and_keeps_the_aspect_ratio() {
        assert_eq!(preview_size(Size::new(2560, 1440)), Size::new(384, 216));
        assert_eq!(preview_size(Size::new(5120, 1440)), Size::new(384, 108));
        assert_eq!(preview_size(Size::new(1080, 1920)), Size::new(122, 216));
    }

    #[test]
    fn preview_never_upscales_a_small_window() {
        assert_eq!(preview_size(Size::new(300, 150)), Size::new(300, 150));
        assert_eq!(preview_size(Size::new(1, 1)), Size::new(2, 2));
    }
}

use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
    RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_QUIT,
};
use windows_capture::capture::{CaptureControlError, GraphicsCaptureApiError as Failure};
use windows_capture::graphics_capture_api::GraphicsCaptureApi;
use windows_future::AsyncActionCompletedHandler;

use super::*;
use crate::config::EncoderChoice;
use crate::encode::{capture_device, device_id};

type Control = CaptureControl<FrameSink, EngineError>;
type CaptureResult = std::result::Result<(), Failure<EngineError>>;

// Even if opening the encoder fails after the first frame, stop the WGC thread.
pub(super) struct Session(pub(super) Option<Control>);

impl Session {
    pub(super) fn stop(mut self) -> Result<()> {
        if let Some(control) = self.0.take() {
            control.stop().map_err(|error| match error {
                CaptureControlError::GraphicsCaptureApiError(failure) => cause(failure),
                other => EngineError::Capture(other.to_string()),
            })?;
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(control) = self.0.take() {
            let _ = control.stop();
        }
    }
}

// The usual start of the library always takes the default card.
pub(super) fn start<T: TryInto<GraphicsCaptureItemType> + Copy + Send + 'static>(
    settings: Settings<(Arc<Shared>, Sender<()>), T>,
    choice: EncoderChoice,
) -> Result<Control> {
    if !matches!(choice, EncoderChoice::Device(_)) {
        return FrameSink::start_free_threaded(settings).map_err(cause);
    }
    let (ready, receiver) = bounded(1);
    let worker = std::thread::Builder::new()
        .name("palaclips-wgc".into())
        .spawn(move || {
            // SAFETY: a fresh worker enters the MTA and balances it on this thread.
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
                .map_err(noted(Failure::FailedToInitWinRT))?;
            let outcome = dispatched(|| {
                let item = (*settings.item())
                    .try_into()
                    .map_err(|_| Failure::ItemConvertFailed)?;
                let device = capture_device(choice).map_err(Failure::NewHandlerError)?;
                // SAFETY: the device is live and the thread owns its immediate context.
                let context = unsafe { device.GetImmediateContext() }
                    .map_err(|e| Failure::NewHandlerError(EngineError::Capture(e.message())))?;
                let sink = FrameSink::new(Context {
                    flags: settings.flags().clone(),
                    device: device.clone(),
                    device_context: context.clone(),
                })
                .map_err(Failure::NewHandlerError)?;
                let sink = Arc::new(Mutex::new(sink));
                let errors = Arc::new(Mutex::new(None));
                // SAFETY: reads the calling thread's ID.
                let thread = unsafe { GetCurrentThreadId() };
                let mut capture = GraphicsCaptureApi::new(
                    device,
                    context,
                    item,
                    sink.clone(),
                    settings.cursor_capture(),
                    settings.draw_border(),
                    settings.secondary_window(),
                    settings.minimum_update_interval(),
                    settings.dirty_region(),
                    settings.color_format(),
                    thread,
                    errors.clone(),
                )
                .map_err(Failure::GraphicsCaptureApiError)?;
                capture
                    .start_capture()
                    .map_err(Failure::GraphicsCaptureApiError)?;
                ready
                    .send((capture.halt_handle(), sink))
                    .map_err(|_| Failure::FailedToStartCaptureThread)?;
                pump()?;
                capture.stop_capture();
                errors
                    .lock()
                    .take()
                    .map_or(Ok(()), |e| Err(Failure::FrameHandlerError(e)))
            });
            // SAFETY: balances the successful RoInitialize above after WinRT objects have dropped.
            unsafe { RoUninitialize() };
            outcome
        })?;
    match receiver.recv() {
        Ok((halt, sink)) => Ok(Control::new(worker, halt, sink)),
        Err(_) => {
            let error = worker
                .join()
                .ok()
                .and_then(|r| r.err())
                .unwrap_or(Failure::FailedToStartCaptureThread);
            Err(cause(error))
        }
    }
}

pub(super) fn check_card(device: &ID3D11Device, choice: EncoderChoice) -> Result<()> {
    let EncoderChoice::Device(wanted) = choice else {
        return Ok(());
    };
    let opened = device_id(device)?;
    if opened == wanted {
        return Ok(());
    }
    tracing::warn!(
        ?wanted,
        ?opened,
        "the capture is not on the chosen graphics card"
    );
    Err(EngineError::AdapterUnavailable)
}

// What was refused keeps its own code, and with it the link to the setting that fixes it.
fn cause(failure: Failure<EngineError>) -> EngineError {
    match failure {
        Failure::NewHandlerError(error) | Failure::FrameHandlerError(error) => error,
        other => EngineError::Capture(other.to_string()),
    }
}

fn noted<E: std::fmt::Display>(
    failure: Failure<EngineError>,
) -> impl FnOnce(E) -> Failure<EngineError> {
    move |error| {
        tracing::warn!(%error, %failure, "capture on the chosen graphics card");
        failure
    }
}

fn dispatched(run: impl FnOnce() -> CaptureResult) -> CaptureResult {
    let options = DispatcherQueueOptions {
        dwSize: size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_NONE,
    };
    // SAFETY: this MTA worker has no dispatcher yet and pumps its own queue.
    let controller = unsafe { CreateDispatcherQueueController(options) }
        .map_err(noted(Failure::FailedToCreateDispatcherQueueController))?;
    let result = run();
    // Why the capture ended says more than a queue that does not close after it.
    result.and(closed(&controller))
}

fn closed(controller: &DispatcherQueueController) -> CaptureResult {
    let action = controller
        .ShutdownQueueAsync()
        .map_err(noted(Failure::FailedToShutdownDispatcherQueue))?;
    // SAFETY: this thread stays in the message loop until the shutdown callback posts WM_QUIT.
    let thread = unsafe { GetCurrentThreadId() };
    action
        .SetCompleted(&AsyncActionCompletedHandler::new(move |_, _| {
            // SAFETY: the message contains no pointers and targets the dispatcher owner.
            unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM::default(), LPARAM::default()) }
        }))
        .map_err(noted(Failure::FailedToSetDispatcherQueueCompletedHandler))?;
    pump()
}

fn pump() -> CaptureResult {
    let mut message = MSG::default();
    loop {
        // SAFETY: the message buffer belongs to this thread. Only dispatch retrieved messages.
        unsafe {
            match GetMessageW(&mut message, None, 0, 0).0 {
                -1 => return Err(Failure::FailedToRunMessageLoop),
                0 => return Ok(()),
                _ => {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_lost_while_the_capture_starts_keeps_its_own_error() {
        let lost = cause(Failure::NewHandlerError(EngineError::AdapterUnavailable));
        assert!(matches!(lost, EngineError::AdapterUnavailable));
        let other = cause(Failure::FailedToInitWinRT);
        assert!(matches!(other, EngineError::Capture(_)));
    }
}

use super::*;

// The only window captured is the one the test opens, and nothing is written to the disk.
#[test]
#[ignore = "requires an interactive Windows desktop and hardware video encoding"]
fn selected_adapter_captures_and_encodes_a_test_window() -> Result<()> {
    use crate::config::{EncoderChoice, VideoCodec};
    use crate::encode::{capture_encoders, device_id};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::w;
    use windows_capture::window::Window;

    keep_mta_alive();
    let encoders = capture_encoders()?;
    let mut checked = 0;
    for info in encoders
        .iter()
        .filter(|e| e.is_available() && e.codec == VideoCodec::H264)
    {
        let Some(card) = &info.adapter else { continue };
        let settings = VideoSettings {
            encoder: EncoderChoice::Device(card.id),
            ..VideoSettings::default()
        };
        // SAFETY: the STATIC class is registered by Windows. No foreign content or callbacks.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("PalaClips WGC test"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                640,
                360,
                None,
                None,
                None,
                None,
            )
        }
        .expect("test window");
        let target = ResolvedTarget::Window(Window::from_raw_hwnd(window.0));
        let opened = start_session(target, &settings, ColorFormat::Bgra8);
        // SAFETY: this thread owns the test window. The frame sink keeps a private texture.
        unsafe { DestroyWindow(window) }.expect("destroy");
        let (shared, session) = opened?;
        session.stop()?;
        let latest = shared.latest().expect("first WGC frame");
        // SAFETY: the frame owns a live Direct3D texture.
        let device = unsafe { latest.texture.0.GetDevice() }.expect("WGC device");
        assert_eq!(device_id(&device)?, card.id);
        let size = Size::new(1280, 720);
        let mut encoder = VideoEncoder::open(
            &device,
            &VideoEncoderSettings {
                encoder: info.name.clone(),
                size,
                fps: 60,
                bitrate_kbps: 5000,
                keyframe_interval_secs: 1.0,
            },
        )?;
        let mut converter = FrameConverter::new(&device, latest.size, size, 60, &encoder)?;
        let mut packets = 0;
        let mut count = |_| {
            packets += 1;
            Ok(())
        };
        for pts in 0..5 {
            let mut frame = encoder.acquire_frame()?;
            converter.convert(&latest.texture.0, &mut frame)?;
            encoder.encode(frame, pts, &mut count)?;
        }
        encoder.finish(&mut count)?;
        assert!(packets > 0);
        println!("{}: {} produced {packets} packets", card.name, info.name);
        checked += 1;
    }
    assert!(checked > 0, "no usable H.264 hardware encoder");
    Ok(())
}

fn failed_encoder() -> Option<output::EncoderThread> {
    let failed = || Err(EngineError::Encoder("device removed".into()));
    Some(std::thread::spawn(failed))
}

impl VideoOutput {
    pub(crate) fn whose_encoder_failed() -> Self {
        Self::ended(failed_encoder())
    }

    pub(crate) fn whose_window_closed() -> Self {
        let closed = || Err(EngineError::CapturedWindowClosed);
        Self::ended(Some(std::thread::spawn(closed)))
    }

    fn ended(thread: Option<output::EncoderThread>) -> Self {
        Self {
            stream: VideoCapture::without_a_screen().stream.clone(),
            packets: bounded(1).1,
            alerts: bounded(1).1,
            stop: Arc::default(),
            thread,
        }
    }
}

impl VideoCapture {
    pub(crate) fn whose_encoder_failed() -> Self {
        let mut capture = Self::without_a_screen();
        capture.encoder_thread = failed_encoder();
        capture
    }

    pub(crate) fn without_a_screen() -> Self {
        Self {
            source: None,
            stream: VideoStream {
                codec_parameters: AVCodecParameters::new(),
                time_base: AVRational { num: 1, den: 60 },
                fps: 60,
                size: Size::new(1920, 1080),
                origin: Hns::ZERO,
            },
            packets: bounded(1).1,
            alert: None,
            alerts: bounded(1).1,
            shared: Arc::new(Shared {
                latest: Mutex::new(None),
                counters: Mutex::default(),
                closed: AtomicBool::new(false),
                broken: AtomicBool::new(false),
                of_a_window: false,
                stop: AtomicBool::new(false),
            }),
            hdr_white: None,
            source_screen: None,
            encoder_thread: None,
            session: None,
        }
    }
}

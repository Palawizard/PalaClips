use super::*;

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

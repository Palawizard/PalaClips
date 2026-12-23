use super::*;

impl VideoCapture {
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
                stop: AtomicBool::new(false),
            }),
            hdr_white: None,
            source_screen: None,
            encoder_thread: None,
            session: None,
        }
    }
}

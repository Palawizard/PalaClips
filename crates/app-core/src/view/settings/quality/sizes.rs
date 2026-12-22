use palaclips_engine::config::{ReplayStorage, VideoCodec};
use palaclips_engine::engine::ReplayEstimate;

use super::{Facts, Scope};
use crate::i18n::{Language, phrase};
use crate::view::format::{UNKNOWN, bytes, dimensions, number};
use crate::view::quality_tabs::QualityTab;

const RAM_SHARE_LIMIT: f64 = 0.4;
const TWO_WORKERS_UP_TO: u64 = 1920 * 1080 * 60;

// From the smallest to the largest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Style {
    Prose,
    Detail,
    Figure,
    Title,
    Headline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub text: String,
    pub style: Style,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line(pub Vec<Part>);

impl Line {
    fn with(mut self, style: Style, text: impl Into<String>) -> Self {
        let text = text.into();
        self.0.push(Part { text, style });
        self
    }

    // The dots between the parts are commas for a screen reader.
    pub fn said(&self) -> String {
        let parts = self.0.iter().map(|part| part.text.as_str());
        parts.collect::<Vec<_>>().join(" ").replace(" · ", ", ")
    }

    pub fn tallest(&self) -> Style {
        let styles = self.0.iter().map(|part| part.style);
        styles.max().unwrap_or(Style::Prose)
    }
}

impl Facts<'_> {
    pub fn lines(&self, tab: QualityTab) -> Vec<Line> {
        match tab {
            QualityTab::Replay => self.replay_lines(),
            QualityTab::Recording => self.recording_lines(),
            QualityTab::Common => self.common_lines(),
        }
    }

    fn about(&self, bytes: u64) -> String {
        let size = self::bytes(self.language, bytes, 0);
        phrase(
            self.language,
            "settings.replay.approx",
            &[("size", size.into())],
        )
    }

    fn lasting(&self, key: &str, name: &str, seconds: u32) -> String {
        let duration = self.duration(seconds);
        phrase(self.language, key, &[(name, duration.into())])
    }

    fn encoder_bytes(&self) -> u64 {
        let codec = self.encoders.processor_codec_of(self.config);
        let bytes = self.replay.zip(codec).map(|(estimate, codec)| {
            let pixels = u64::from(estimate.width) * u64::from(estimate.height);
            encoder_bytes(codec, pixels, self.config.video.fps)
        });
        bytes.unwrap_or_default()
    }

    fn encoder_memory(&self) -> Option<String> {
        let bytes = Some(self.encoder_bytes()).filter(|bytes| *bytes > 0)?;
        let size = self::bytes(self.language, bytes, 0);
        Some(phrase(
            self.language,
            "settings.replay.encoderMemory",
            &[("size", size.into())],
        ))
    }

    fn technical(&self, estimate: &ReplayEstimate, scope: Scope) -> String {
        let fps = scope.video(self.config).fps;
        let tracks = estimate.audio_tracks;
        let facts = [
            dimensions(estimate.width, estimate.height),
            self.unit("units.fps", fps),
            mbps_text(self.language, estimate.video_kbps),
            phrase(
                self.language,
                "settings.replay.audioTracks",
                &[("count", tracks.into())],
            ),
        ];
        facts.join(" · ")
    }

    fn replay_lines(&self) -> Vec<Line> {
        let replay = &self.config.replay;
        let clip = |seconds: u32, minute: u64| self.about(minute * u64::from(seconds) / 60);
        let per_clip = self.lasting("settings.replay.perClip", "duration", replay.duration_secs);
        let Some(estimate) = self.replay else {
            let unknown = Line::default().with(Style::Headline, UNKNOWN);
            return vec![unknown.with(Style::Prose, per_clip)];
        };
        let minute = estimate.file_bytes_per_minute;
        let mut lines = vec![
            Line::default()
                .with(Style::Headline, clip(replay.duration_secs, minute))
                .with(Style::Prose, per_clip)
                .with(Style::Prose, "·")
                .with(Style::Figure, self.about(minute))
                .with(Style::Prose, self.text("settings.replay.perMinute")),
        ];
        let technical = [
            Some(self.technical(estimate, Scope::Replay)),
            self.encoder_memory(),
        ];
        let technical: Vec<String> = technical.into_iter().flatten().collect();
        lines.push(Line::default().with(Style::Detail, technical.join(" · ")));
        if replay.after_secs > 0 {
            let after = self.lasting("settings.replay.withAfter", "after", replay.after_secs);
            let whole = replay.duration_secs + replay.after_secs;
            let line = Line::default().with(Style::Prose, after);
            lines.push(line.with(Style::Figure, clip(whole, minute)));
        }
        let place = match replay.storage {
            ReplayStorage::Ram => "settings.replay.inRam",
            ReplayStorage::Disk => "settings.replay.onDisk",
        };
        lines.push(
            Line::default()
                .with(Style::Prose, self.text("settings.replay.bufferSize"))
                .with(Style::Figure, bytes(self.language, estimate.bytes, 0))
                .with(Style::Prose, self.text(place)),
        );
        lines
    }

    fn recording_lines(&self) -> Vec<Line> {
        let per_minute = self.text("settings.replay.perMinute");
        let Some(estimate) = self.recording else {
            let unknown = Line::default().with(Style::Title, UNKNOWN);
            return vec![unknown.with(Style::Prose, per_minute)];
        };
        let minute = estimate.file_bytes_per_minute;
        let mut lines = vec![
            Line::default()
                .with(Style::Title, self.about(minute))
                .with(Style::Prose, per_minute)
                .with(Style::Prose, "·")
                .with(Style::Figure, self.about(minute * 60))
                .with(Style::Prose, self.text("settings.replay.perHour")),
        ];
        if self.config.record.video.is_some() {
            let technical = self.technical(estimate, Scope::Recording);
            lines.push(Line::default().with(Style::Detail, technical));
        }
        lines
    }

    fn common_lines(&self) -> Vec<Line> {
        let line = |name: &str, estimate: Option<&ReplayEstimate>| {
            let size = estimate.map(|estimate| self.about(estimate.file_bytes_per_minute));
            Line::default()
                .with(Style::Prose, self.text(name))
                .with(Style::Figure, size.unwrap_or_else(|| UNKNOWN.to_owned()))
                .with(Style::Prose, self.text("settings.replay.perMinute"))
        };
        let mut lines = vec![
            line("settings.replay.replayPart", self.replay),
            line("settings.replay.recordingPart", self.recording),
        ];
        let memory = self.encoder_memory();
        lines.extend(memory.map(|memory| Line::default().with(Style::Detail, memory)));
        lines
    }

    pub fn ram_alert(&self) -> Option<String> {
        if self.config.replay.storage != ReplayStorage::Ram {
            return None;
        }
        let (estimate, free) = (self.replay?, self.free_memory?);
        let share = (estimate.bytes + self.encoder_bytes()) as f64 / free as f64;
        if share <= RAM_SHARE_LIMIT {
            return None;
        }
        let params = [
            ("percent", number(self.language, share * 100.0, 0).into()),
            ("free", bytes(self.language, free, 0).into()),
        ];
        Some(phrase(self.language, "settings.replay.ramAlert", &params))
    }
}

fn encoder_bytes(codec: VideoCodec, pixels: u64, fps: u32) -> u64 {
    match codec {
        VideoCodec::H264 if pixels * u64::from(fps) <= TWO_WORKERS_UP_TO => {
            25_000_000 + 70 * pixels
        }
        VideoCodec::H264 => 40_000_000 + 84 * pixels,
        VideoCodec::Av1 => 25_000_000 + 57 * pixels,
        VideoCodec::Hevc => 0,
    }
}

pub fn mbps_text(language: Language, kbps: u32) -> String {
    let mbps = number(language, f64::from(kbps) / 1_000.0, 1);
    phrase(language, "units.mbps", &[("value", mbps.into())])
}

#[cfg(test)]
mod tests {
    use palaclips_engine::EngineConfig;
    use palaclips_engine::config::{EncoderChoice, OutputResolution, RecordVideo, VideoQuality};
    use palaclips_engine::encode::{EncoderInfo, Size};
    use palaclips_engine::engine::estimate_replay_of;

    use super::*;
    use crate::view::settings::quality::encoders::Encoders;

    const SCREEN: Size = Size {
        width: 2560,
        height: 1440,
    };
    const GIB: u64 = 1024 * 1024 * 1024;

    struct Shown {
        config: EngineConfig,
        measured: bool,
        encoders: Encoders,
        free_memory: Option<u64>,
    }

    impl Shown {
        fn new(change: impl Fn(&mut EngineConfig)) -> Self {
            let mut config = EngineConfig::default();
            config.video.quality = VideoQuality::Custom;
            config.video.bitrate_kbps = 40_000;
            change(&mut config);
            Self {
                config,
                measured: true,
                encoders: Encoders::default(),
                free_memory: None,
            }
        }

        fn read<T>(&self, language: Language, read: impl Fn(&Facts<'_>) -> T) -> T {
            let apart = self.config.for_recording();
            let estimate = |config| self.measured.then(|| estimate_replay_of(config, SCREEN));
            let (replay, recording) = (estimate(&self.config), estimate(&apart));
            read(&Facts {
                language,
                config: &self.config,
                replay: replay.as_ref(),
                recording: recording.as_ref(),
                encoders: &self.encoders,
                free_memory: self.free_memory,
            })
        }

        fn said(&self, language: Language, lines: impl Fn(&Facts<'_>) -> Vec<Line>) -> String {
            let lines = self.read(language, lines);
            let said: Vec<String> = lines.iter().map(Line::said).collect();
            said.join("\n").replace(['\u{202f}', '\u{a0}'], " ")
        }
    }

    #[test]
    fn a_clip_says_its_size_its_format_and_the_memory_it_waits_in() {
        let mut shown = Shown::new(|config| config.replay.after_secs = 30);
        let expected = "≈ 293 Mo par clip de 1 min, ≈ 293 Mo par minute\n\
            2560×1440, 60 i/s, 40 Mb/s, 3 pistes audio\n\
            Avec 30 s après : ≈ 440 Mo\n\
            Tampon : 326 Mo en RAM";
        assert_eq!(
            shown.said(Language::Fr, |facts| facts.replay_lines()),
            expected
        );
        shown.config.replay.after_secs = 0;
        shown.config.replay.storage = ReplayStorage::Disk;
        let expected = "≈ 293 MB per 1 min clip, ≈ 293 MB per minute\n\
            2560×1440, 60 fps, 40 Mb/s, 3 audio tracks\n\
            Buffer: 326 MB on disk";
        assert_eq!(
            shown.said(Language::En, |facts| facts.replay_lines()),
            expected
        );
    }

    #[test]
    fn a_recording_only_says_its_format_when_it_is_its_own() {
        let mut shown = Shown::new(|_| {});
        let same = shown.said(Language::Fr, |facts| facts.recording_lines());
        assert_eq!(same, "≈ 293 Mo par minute, ≈ 17,2 Go par heure");
        shown.config.record.video = Some(RecordVideo {
            fps: 30,
            resolution: OutputResolution::Height { height: 1080 },
            bitrate_kbps: 12_500,
            ..RecordVideo::from_video(&shown.config.video)
        });
        let own = shown.said(Language::Fr, |facts| facts.recording_lines());
        let format = own.lines().last();
        assert_eq!(format, Some("1920×1080, 30 i/s, 12,5 Mb/s, 3 pistes audio"));
    }

    #[test]
    fn a_line_stands_on_its_tallest_part() {
        let shown = Shown::new(|config| config.replay.after_secs = 30);
        let lines = shown.read(Language::Fr, |facts| facts.lines(QualityTab::Replay));
        let tallest: Vec<Style> = lines.iter().map(Line::tallest).collect();
        let expected = [Style::Headline, Style::Detail, Style::Figure, Style::Figure];
        assert_eq!(tallest, expected);
    }

    #[test]
    fn sizes_that_are_not_measured_are_not_invented() {
        let mut shown = Shown::new(|_| {});
        shown.measured = false;
        shown.free_memory = Some(1);
        let replay = shown.said(Language::Fr, |facts| facts.replay_lines());
        assert_eq!(replay, "— par clip de 1 min");
        let recording = shown.said(Language::Fr, |facts| facts.recording_lines());
        assert_eq!(recording, "— par minute");
        let common = shown.said(Language::Fr, |facts| facts.common_lines());
        assert_eq!(common, "Replay — par minute\nEnregistrement — par minute");
        assert_eq!(shown.read(Language::Fr, |facts| facts.ram_alert()), None);
    }

    #[test]
    fn the_processor_adds_the_memory_of_its_encoder() {
        let shown = Shown::new(|config| {
            config.video.encoder = EncoderChoice::Cpu;
            config.video.fps = 30;
        });
        let common = shown.said(Language::Fr, |facts| facts.common_lines());
        assert_eq!(common.lines().last(), Some("encodeur ≈ 270 Mo en RAM"));
        let replay = shown.said(Language::Fr, |facts| facts.replay_lines());
        assert!(replay.contains("3 pistes audio, encodeur ≈ 270 Mo en RAM"));
        let pixels = 1920 * 1080;
        let two_workers = encoder_bytes(VideoCodec::H264, pixels, 60);
        let four_workers = encoder_bytes(VideoCodec::H264, pixels, 61);
        assert!(two_workers < four_workers);
    }

    #[test]
    fn the_codec_that_replaces_hevc_on_the_processor_is_the_one_counted() {
        let mut shown = Shown::new(|config| {
            config.video.encoder = EncoderChoice::Cpu;
            config.video.codec = VideoCodec::Hevc;
        });
        assert_eq!(
            shown.read(Language::Fr, |facts| facts.encoder_memory()),
            None
        );
        shown.encoders.answered(Ok(vec![EncoderInfo {
            name: "h264_mf".into(),
            description: String::new(),
            codec: VideoCodec::H264,
            hardware: false,
            failure: None,
        }]));
        let memory = shown.read(Language::Fr, |facts| facts.encoder_memory());
        assert!(memory.is_some());
    }

    #[test]
    fn a_buffer_over_two_fifths_of_the_free_memory_is_told() {
        let mut shown = Shown::new(|config| config.replay.duration_secs = 600);
        shown.free_memory = Some(16 * GIB);
        let alert = |shown: &Shown| shown.read(Language::En, |facts| facts.ram_alert());
        assert_eq!(alert(&shown), None);
        shown.free_memory = Some(4 * GIB);
        let expected = "This buffer would take 76% of the free RAM (4 GB).";
        assert_eq!(alert(&shown).as_deref(), Some(expected));
        shown.config.replay.storage = ReplayStorage::Disk;
        assert_eq!(alert(&shown), None);
    }
}

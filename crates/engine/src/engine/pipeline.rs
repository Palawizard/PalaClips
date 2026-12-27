use std::sync::Arc;

use crossbeam_channel::{Receiver, Select, Sender};
use parking_lot::Mutex;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::avutil::AVRational;

use self::buffer::Buffer;
use super::estimate::ring_window;
use super::tracks::{audio_sources, mixdowns, track_descriptors};
use super::writers::Writers;
use crate::audio::{AudioTrack, PeakMeter, TrackSpec};
use crate::awake::AwakeWatch;
use crate::capture::{VideoCapture, VideoOutput, VideoStream, output_adapter};
use crate::clock::Hns;
use crate::config::{CaptureTarget, EncoderChoice, EngineConfig};
use crate::encode::{EncoderInfo, try_capture_route, working_encoder};
use crate::error::Result;
use crate::events::{EngineEvent, Localized, SourceMode, tell};
use crate::foreground::{CurrentGame, ForegroundWatch};
use crate::mux::MuxStream;
use crate::perf::{FrameHistory, ProcessUsage};
use crate::record::{RecordLayout, RecordTarget, Recorder};
use crate::replay::{PacketRing, PostRollCut, ReplayPacket, Spool};
use crate::{paths, sources};

mod buffer;
mod clip;
mod measures;
mod post_roll;
mod pump;
mod recording;

const STATS_INTERVAL: Hns = Hns::from_millis(1_000);

pub(in crate::engine) struct Pipeline {
    pub(in crate::engine) capture: VideoCapture,
    pub(in crate::engine) tracks: Vec<AudioTrack>,
    pub(in crate::engine) video: VideoStream,
    pub(in crate::engine) specs: Vec<MuxStream>,
    pub(in crate::engine) sound_packet: Hns,
    pub(in crate::engine) time_bases: Vec<AVRational>,
    pub(in crate::engine) receivers: Vec<Receiver<AVPacket>>,
    pub(in crate::engine) alerts: Vec<Receiver<EngineEvent>>,
    pub(in crate::engine) meters: Vec<PeakMeter>,
    pub(in crate::engine) level_interval: Option<Hns>,
    pub(in crate::engine) next_levels: Hns,
    pub(in crate::engine) rings: Vec<PacketRing<ReplayPacket>>,
    pub(in crate::engine) spool: Option<Spool>,
    pub(in crate::engine) game: Arc<Mutex<CurrentGame>>,
    pub(in crate::engine) _foreground: Option<ForegroundWatch>,
    pub(in crate::engine) next_stats: Hns,
    pub(in crate::engine) awake: AwakeWatch,
    pub(in crate::engine) recorder: Option<Recorder>,
    pub(in crate::engine) pending_record: Option<PendingRecord>,
    pub(in crate::engine) record_output: Option<RecordOutput>,
    pub(in crate::engine) post_roll: Option<PostRoll>,
    pub(in crate::engine) encoder: EncoderInfo,
    pub(in crate::engine) performance: Option<(ProcessUsage, FrameHistory)>,
    pub(in crate::engine) writers: Writers,
}

pub(in crate::engine) struct RecordOutput {
    pub(in crate::engine) output: VideoOutput,
    pub(in crate::engine) time_base: AVRational,
    pub(in crate::engine) pending: Option<PendingRecord>,
}

pub(in crate::engine) struct PostRoll {
    pub(in crate::engine) recorder: Recorder,
    pub(in crate::engine) cut: PostRollCut,
}

pub(in crate::engine) struct PendingRecord {
    pub(in crate::engine) target: RecordTarget,
    pub(in crate::engine) layout: RecordLayout,
    pub(in crate::engine) events: Sender<EngineEvent>,
}

fn open_capture(config: &EngineConfig) -> Result<(VideoCapture, EncoderInfo, EncoderChoice)> {
    let saved = config.video.encoder;
    let output = (saved == EncoderChoice::Auto)
        .then(|| output_adapter(&config.capture))
        .flatten();
    try_capture_route(saved, output.as_ref(), |choice| {
        let mut video = config.video.clone();
        video.encoder = choice;
        let mut encoder = working_encoder(video.codec, choice)?;
        if choice != saved {
            if let Some(record) = config.record.video
                && record.codec != video.codec
            {
                working_encoder(record.codec, choice)?;
            }
            encoder.adapter.clone_from(&output);
        }
        crate::capture::set_gpu_priority(video.gpu_priority);
        let capture = VideoCapture::start(&config.capture, &video, &encoder.name)?;
        let active = match choice {
            EncoderChoice::Auto if encoder.hardware => EncoderChoice::Hardware,
            EncoderChoice::Auto => EncoderChoice::Cpu,
            _ => choice,
        };
        Ok((capture, encoder, active))
    })
}

impl Pipeline {
    pub(in crate::engine) fn start(
        config: &EngineConfig,
        events: &Sender<EngineEvent>,
    ) -> Result<Self> {
        let (capture, encoder, active) = open_capture(config)?;
        if let Some(alert) = capture.alert() {
            tell(events, alert.clone());
        }
        let video = capture.stream().clone();
        let tracks = start_tracks(config, video.origin)?;
        let specs = mux_streams(&video, &tracks);
        let window = ring_window(config);
        let buffer = Buffer::open(&config.replay, paths::replay_spool_dir)?;
        let game = Arc::new(Mutex::new(CurrentGame::of(config)));
        let foreground = follow_foreground(&game)?;
        announce(
            events,
            capture_started(config, &capture, active),
            buffer.alert,
        );
        tracing::info!(
            encoder = %encoder.name,
            width = video.size.width,
            height = video.size.height,
            fps = video.fps,
            tracks = tracks.len(),
            duration_s = config.replay.duration_secs,
            storage = ?config.replay.storage,
            "replay armed"
        );
        Ok(Self {
            time_bases: specs.iter().map(|spec| spec.time_base).collect(),
            rings: specs.iter().map(|_| PacketRing::new(window)).collect(),
            alerts: std::iter::once(capture.alerts().clone())
                .chain(tracks.iter().map(|track| track.alerts().clone()))
                .collect(),
            receivers: std::iter::once(capture.packets().clone())
                .chain(tracks.iter().map(|track| track.packets().clone()))
                .collect(),
            meters: tracks.iter().map(|track| track.meter().clone()).collect(),
            level_interval: None,
            next_levels: Hns::ZERO,
            capture,
            tracks,
            video,
            specs,
            sound_packet: config.audio.codec.packet(),
            spool: buffer.spool,
            game,
            _foreground: foreground,
            next_stats: Hns::now() + STATS_INTERVAL,
            awake: AwakeWatch::new(Hns::now()),
            recorder: None,
            pending_record: None,
            record_output: None,
            post_roll: None,
            encoder,
            performance: None,
            writers: Writers::default(),
        })
    }

    pub(in crate::engine) fn set_window(&mut self, window: Hns) {
        for ring in &mut self.rings {
            ring.set_window(window);
        }
    }

    fn recheck_game(&self) {
        let mut game = self.game.lock();
        if game.recheck(sources::is_running) {
            tracing::info!(game = ?game.exe_name(), "game running, the old one is closed");
        }
    }

    pub(in crate::engine) fn game_exe(&self) -> Option<String> {
        self.recheck_game();
        self.game.lock().exe_name().map(str::to_owned)
    }

    pub(in crate::engine) fn stop(self) {
        let Self {
            capture,
            tracks,
            receivers,
            recorder,
            post_roll,
            ..
        } = self;
        if let Some(recorder) = recorder {
            recorder.stop();
        }
        if let Some(post_roll) = post_roll {
            post_roll.recorder.stop();
        }
        let drain = std::thread::spawn(move || drain_until_closed(&receivers));
        if let Err(error) = capture.stop() {
            tracing::warn!(%error, "video capture ending");
        }
        let now = Hns::now();
        for track in tracks {
            if let Err(error) = track.stop(now) {
                tracing::warn!(%error, "an audio track is ending");
            }
        }
        drain.join().ok();
        tracing::info!("replay disarmed");
    }
}

// The start clears the alerts of the capture before: the one of the buffer comes after it.
fn announce(events: &Sender<EngineEvent>, started: EngineEvent, alert: Option<EngineEvent>) {
    tell(events, started);
    if let Some(alert) = alert {
        tell(events, alert);
    }
}

fn start_tracks(config: &EngineConfig, origin: Hns) -> Result<Vec<AudioTrack>> {
    let sources = audio_sources(config);
    let plan = mixdowns(&config.audio, &sources);
    sources
        .into_iter()
        .zip(plan)
        .enumerate()
        .map(|(index, ((source, title, offset_ms), mixdown))| {
            let spec = TrackSpec {
                source,
                title,
                sync_offset: Hns::from_millis(offset_ms.into()),
                codec: config.audio.codec,
                kbps: config.audio.bitrate_kbps,
            };
            AudioTrack::start(index, spec, origin, mixdown)
        })
        .collect()
}

fn mux_streams(video: &VideoStream, tracks: &[AudioTrack]) -> Vec<MuxStream> {
    let video = MuxStream {
        codec_parameters: video.codec_parameters.clone(),
        time_base: video.time_base,
        frame_rate: Some(video.fps),
        title: None,
    };
    let sounds = tracks.iter().map(|track| MuxStream {
        codec_parameters: track.stream().codec_parameters.clone(),
        time_base: track.stream().time_base,
        frame_rate: None,
        title: Some(track.stream().title.clone()),
    });
    std::iter::once(video).chain(sounds).collect()
}

fn follow_foreground(game: &Arc<Mutex<CurrentGame>>) -> Result<Option<ForegroundWatch>> {
    if !game.lock().follows_foreground() {
        return Ok(None);
    }
    let game = game.clone();
    ForegroundWatch::start(move |window| {
        let mut game = game.lock();
        if game.on_foreground(&window, sources::is_running) {
            tracing::info!(game = ?game.exe_name(), "game running");
        } else if window.covers_monitor
            && game
                .exe_name()
                .is_none_or(|exe| !exe.eq_ignore_ascii_case(&window.exe_name))
        {
            tracing::info!(?window, game = ?game.exe_name(), "fullscreen window, same game");
        }
    })
    .map(Some)
}

fn capture_started(
    config: &EngineConfig,
    capture: &VideoCapture,
    active: EncoderChoice,
) -> EngineEvent {
    let video = capture.stream();
    EngineEvent::CaptureStarted {
        active_encoder: active,
        source: capture_label(&config.capture, capture.alert().is_some()),
        width: video.size.width,
        height: video.size.height,
        fps: video.fps,
        source_mode: capture.source_mode().unwrap_or(SourceMode {
            width: video.size.width,
            height: video.size.height,
            refresh_hz: None,
        }),
        tracks: track_descriptors(config),
        config: Box::new(config.clone()),
    }
}

fn drain_until_closed(receivers: &[Receiver<AVPacket>]) {
    let mut select = Select::new();
    for receiver in receivers {
        select.recv(receiver);
    }
    let mut open = receivers.len();
    while open > 0 {
        let operation = select.select();
        let index = operation.index();
        if operation.recv(&receivers[index]).is_err() {
            select.remove(index);
            open -= 1;
        }
    }
}

fn capture_label(target: &CaptureTarget, fell_back: bool) -> Localized {
    match target {
        CaptureTarget::PrimaryMonitor => Localized::new("source_primary_screen"),
        CaptureTarget::Monitor { device_name, .. } => {
            Localized::new("source_screen").with("name", device_name)
        }
        CaptureTarget::Window { exe_name, .. } if fell_back => {
            Localized::new("source_window_fallback").with("exe", exe_name)
        }
        CaptureTarget::Window { exe_name, .. } => {
            Localized::new("source_window").with("exe", exe_name)
        }
    }
}

#[cfg(test)]
mod tests {
    use rsmpeg::ffi;

    use super::*;
    use crate::config::{AppTrack, AudioCodec};

    #[test]
    fn the_alert_of_the_buffer_comes_after_the_start_of_the_capture() {
        let (events, received) = crossbeam_channel::unbounded();
        let [started, alert] = [1.0, 2.0].map(|buffered_secs| EngineEvent::ReplayStats {
            buffered_secs,
            bytes: 0,
        });
        announce(&events, started.clone(), Some(alert.clone()));
        announce(&events, started.clone(), None);
        let told: Vec<_> = received.try_iter().collect();
        assert_eq!(
            format!("{told:?}"),
            format!("{:?}", [&started, &alert, &started])
        );
    }

    #[test]
    fn every_track_is_written_in_the_codec_chosen() {
        let ids = [ffi::AV_CODEC_ID_AAC, ffi::AV_CODEC_ID_OPUS];
        for (codec, id) in AudioCodec::ALL.into_iter().zip(ids) {
            let mut config = EngineConfig::default();
            config.audio.codec = codec;
            config.audio.record_full_mix = false;
            config.audio.record_microphone = false;
            config.audio.auto_game_track = false;
            config.audio.app_tracks = vec![AppTrack {
                exe_name: "palaclips-not-running.exe".into(),
                label: "App".into(),
                enabled: true,
                sync_offset_ms: 0,
            }];
            let tracks = start_tracks(&config, Hns::now()).expect("tracks");
            let written = tracks
                .iter()
                .map(|track| track.stream().codec_parameters.codec_id);
            assert_eq!(written.collect::<Vec<_>>(), [id], "{codec:?}");
            for track in tracks {
                track.stop(Hns::now()).expect("stopped");
            }
        }
    }

    #[test]
    fn capture_label_names_the_window_or_its_fallback_screen() {
        let window = CaptureTarget::Window {
            exe_name: "FortniteClient-Win64-Shipping.exe".into(),
            title_hint: None,
        };
        let direct = capture_label(&window, false);
        assert_eq!(direct.code, "source_window");
        assert_eq!(direct.params["exe"], "FortniteClient-Win64-Shipping.exe");
        assert_eq!(capture_label(&window, true).code, "source_window_fallback");
        assert_eq!(
            capture_label(&CaptureTarget::PrimaryMonitor, false).code,
            "source_primary_screen"
        );
    }
}

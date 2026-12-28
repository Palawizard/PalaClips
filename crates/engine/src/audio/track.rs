use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, bounded};
use rsmpeg::avcodec::{AVCodecParameters, AVPacket};
use rsmpeg::avutil::AVRational;
use wasapi::{
    AudioCaptureClient, AudioClient, DeviceEnumerator, DeviceEventCallbacks, Direction, Handle,
    Role, SampleType, StreamMode, WasapiError, WaveFormat, initialize_mta,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_IN_USE;
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, PROCESS_SYNCHRONIZE, SetEvent, WaitForMultipleObjects,
};

use super::filler::{FillStats, GapFiller};
use super::mixdown::{MixBus, MixIn, Mixdown};
use super::sum::StreamSum;
use super::{AudioSource, CHANNELS, PeakMeter, SAMPLE_RATE};
use crate::awake::AwakeWatch;
use crate::clock::Hns;
use crate::config::AudioCodec;
use crate::encode::SoundEncoder;
use crate::error::{EngineError, Result};
use crate::events::{EngineEvent, Localized, Severity, TrackState, tell};
use crate::foreground::{ForegroundWatch, ForegroundWindow};
use crate::sources;

const BUFFER_DURATION_HNS: i64 = 2_000_000;
const BYTES_PER_FRAME: usize = CHANNELS * size_of::<f32>();
const EXCLUSIVE_RETRY_MS: u32 = 1_000;
const END_GRACE_MS: i64 = 250;
const SILENCE_WAKE_MS: u32 = 50;
const SILENCE_LAG_MS: i64 = 100;
const APP_RETRY_MS: u32 = 1_000;
const FOREGROUND_QUEUE: usize = 16;
const SILENT_CHECK_MS: i64 = 1_000;
const SILENT_AFTER_MS: i64 = 3_000;
const SILENT_CHECKS_BEFORE_ALERT: u32 = 2;
const SESSION_SIGNAL_PEAK: f32 = 0.001;
const PACKET_QUEUE: usize = 256;
const ALERT_QUEUE: usize = 32;
const MIXDOWN_END_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct AudioStream {
    pub codec_parameters: AVCodecParameters,
    pub time_base: AVRational,
    pub title: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioTrackStats {
    pub packets: u64,
    pub fill: FillStats,
    pub peak: f32,
    pub device_switches: u64,
    pub silent_alerts: u64,
}

pub struct AudioTrack {
    stream: AudioStream,
    packets: Receiver<AVPacket>,
    alerts: Receiver<EngineEvent>,
    meter: PeakMeter,
    stop: Arc<Waitable>,
    end: Arc<AtomicI64>,
    thread: Option<JoinHandle<Result<AudioTrackStats>>>,
}

impl std::fmt::Debug for AudioTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioTrack")
            .field("title", &self.stream.title)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackSpec {
    pub source: AudioSource,
    pub title: String,
    pub sync_offset: Hns,
    pub codec: AudioCodec,
    pub kbps: u32,
}

impl AudioTrack {
    pub fn start(index: usize, spec: TrackSpec, origin: Hns, mixdown: Mixdown) -> Result<Self> {
        let TrackSpec {
            source,
            title,
            sync_offset,
            codec,
            kbps,
        } = spec;
        let encoder = SoundEncoder::open(codec, SAMPLE_RATE, CHANNELS, kbps)?;
        let stream = AudioStream {
            codec_parameters: encoder.codec_parameters(),
            time_base: encoder.time_base(),
            title: title.clone(),
        };
        let (packet_tx, packets) = bounded(PACKET_QUEUE);
        let (alert_tx, alerts) = bounded(ALERT_QUEUE);
        let stop = Arc::new(Waitable::event()?);
        let end = Arc::new(AtomicI64::new(i64::MIN));
        let meter = PeakMeter::default();
        let worker = Worker {
            index,
            meter: meter.clone(),
            source,
            title,
            awake: AwakeWatch::new(origin),
            filler: GapFiller::new(origin),
            sum: StreamSum::new(origin),
            summed: Vec::new(),
            next_root_scan: Hns::ZERO,
            sync_offset,
            stats: AudioTrackStats::default(),
            filled: Vec::new(),
            mixing: match mixdown {
                Mixdown::None => Mixing::None,
                Mixdown::Feed { bus, duplicates } => Mixing::Feed(bus, duplicates),
                Mixdown::Mix { buses, lag_ms } => {
                    Mixing::Mix(MixIn::new(buses, lag_ms), Vec::new())
                }
            },
            encoder,
            packets: packet_tx,
            alerts: alert_tx,
            stop: stop.clone(),
            end: end.clone(),
            app: None,
            foreground: None,
            silence: SilenceWatch::default(),
            reported: None,
        };
        let thread = std::thread::Builder::new()
            .name(format!("palaclips-audio-{}", worker.title))
            .spawn(move || worker.run())?;
        Ok(Self {
            stream,
            packets,
            alerts,
            meter,
            stop,
            end,
            thread: Some(thread),
        })
    }

    pub fn stream(&self) -> &AudioStream {
        &self.stream
    }

    pub fn packets(&self) -> &Receiver<AVPacket> {
        &self.packets
    }

    pub fn alerts(&self) -> &Receiver<EngineEvent> {
        &self.alerts
    }

    pub fn meter(&self) -> &PeakMeter {
        &self.meter
    }

    pub fn finish_at(&self, until: Hns) {
        self.end.store(until.0, Ordering::Relaxed);
        self.stop.set();
    }

    pub fn stop(mut self, until: Hns) -> Result<AudioTrackStats> {
        self.shutdown(until)
    }

    fn shutdown(&mut self, until: Hns) -> Result<AudioTrackStats> {
        if self.end.load(Ordering::Relaxed) == i64::MIN {
            self.finish_at(until);
        }
        match self.thread.take() {
            Some(thread) => thread
                .join()
                .map_err(|_| EngineError::Audio("the audio thread panicked".into()))?,
            None => Ok(AudioTrackStats::default()),
        }
    }
}

impl Drop for AudioTrack {
    fn drop(&mut self) {
        if self.thread.is_some()
            && let Err(error) = self.shutdown(Hns::now())
        {
            tracing::warn!(%error, "audio track ending");
        }
    }
}

struct Worker {
    index: usize,
    meter: PeakMeter,
    source: AudioSource,
    title: String,
    awake: AwakeWatch,
    filler: GapFiller,
    sum: StreamSum,
    summed: Vec<f32>,
    next_root_scan: Hns,
    sync_offset: Hns,
    stats: AudioTrackStats,
    filled: Vec<f32>,
    mixing: Mixing,
    encoder: SoundEncoder,
    packets: Sender<AVPacket>,
    alerts: Sender<EngineEvent>,
    stop: Arc<Waitable>,
    end: Arc<AtomicI64>,
    app: Option<AttachedApp>,
    foreground: Option<ForegroundSignal>,
    silence: SilenceWatch,
    reported: Option<(TrackState, Option<String>)>,
}

enum Mixing {
    None,
    Feed(MixBus, Vec<String>),
    Mix(MixIn, Vec<f32>),
}

#[derive(Clone)]
struct AttachedApp {
    exe_name: String,
    pids: Vec<u32>,
}

impl AttachedApp {
    fn label(&self) -> String {
        let pids: Vec<String> = self.pids.iter().map(u32::to_string).collect();
        format!("{} (PID {})", self.exe_name, pids.join(", "))
    }
}

struct ForegroundSignal {
    _watch: ForegroundWatch,
    changed: Arc<Waitable>,
    windows: Receiver<ForegroundWindow>,
}

#[derive(Debug, Default)]
struct SilenceWatch {
    last_signal: Hns,
    next_check: Hns,
    signal_checks: u32,
    reported: bool,
}

impl SilenceWatch {
    fn new(now: Hns) -> Self {
        Self {
            last_signal: now,
            ..Self::default()
        }
    }

    fn on_signal(&mut self, now: Hns) {
        self.last_signal = now;
        self.signal_checks = 0;
        self.reported = false;
    }

    fn check_due(&mut self, now: Hns) -> bool {
        if now < self.next_check || now - self.last_signal < Hns::from_millis(SILENT_AFTER_MS) {
            return false;
        }
        self.next_check = now + Hns::from_millis(SILENT_CHECK_MS);
        true
    }

    fn should_alert(&mut self, session_peak: f32) -> bool {
        if session_peak <= SESSION_SIGNAL_PEAK {
            return false;
        }
        self.signal_checks += 1;
        if self.signal_checks < SILENT_CHECKS_BEFORE_ALERT || self.reported {
            return false;
        }
        self.reported = true;
        true
    }
}

enum Wake {
    Stop,
    Reopen,
}

impl Worker {
    #[expect(clippy::too_many_lines)]
    fn run(mut self) -> Result<AudioTrackStats> {
        initialize_mta()
            .ok()
            .map_err(|error| EngineError::Audio(error.message()))?;
        let enumerator = DeviceEnumerator::new().map_err(audio_error)?;
        let default_changed = Arc::new(Waitable::event()?);
        let devices_changed = Arc::new(Waitable::event()?);
        let direction = self.direction();
        let follows_default = !self.source.is_application()
            && self.source != AudioSource::DesktopExceptPalaClips
            && self.device_id().is_none();
        let mut callbacks = DeviceEventCallbacks::new();
        callbacks.set_default_device_callback({
            let default_changed = default_changed.clone();
            move |changed, role, _| {
                if changed == direction && role == Role::Console {
                    default_changed.set();
                }
            }
        });
        callbacks.set_device_state_callback({
            let devices_changed = devices_changed.clone();
            move |_, _| devices_changed.set()
        });
        callbacks.set_device_added_callback({
            let devices_changed = devices_changed.clone();
            move |_| devices_changed.set()
        });
        let _registration = enumerator
            .register_notification_callback(callbacks)
            .map_err(audio_error)?;

        let mut buffer = Vec::new();
        let mut samples = Vec::new();
        let mut current_device: Option<String> = None;
        let mut unavailable_reported = false;
        self.foreground = self.watch_foreground()?;
        let mut waits_for_device = vec![
            self.stop.handle(),
            default_changed.handle(),
            devices_changed.handle(),
        ];
        if let Some(foreground) = &self.foreground {
            waits_for_device.push(foreground.changed.handle());
        }

        if self.source == AudioSource::TracksMix {
            self.report(TrackState::Capturing, None);
            while !self.idle(&[self.stop.handle()], None)? {}
        }

        while self.source != AudioSource::TracksMix {
            let opened = if self.source.is_application() {
                match self.attach() {
                    Some(app) => open_app_streams(&app),
                    None => {
                        self.report(TrackState::Waiting, None);
                        if self.idle(&waits_for_device, Some(APP_RETRY_MS))? {
                            break;
                        }
                        continue;
                    }
                }
            } else {
                open_stream(&enumerator, &self.source).map(|stream| vec![stream])
            };
            let streams = match opened {
                Ok(streams) => streams,
                Err(error) => {
                    let in_use = is_device_in_use(&error);
                    if !unavailable_reported {
                        unavailable_reported = true;
                        self.alert_unavailable(&error, in_use);
                        self.report(TrackState::Unavailable, None);
                    }
                    if self.idle(&waits_for_device, in_use.then_some(EXCLUSIVE_RETRY_MS))? {
                        break;
                    }
                    continue;
                }
            };
            unavailable_reported = false;
            let name = match (&self.app, self.source.is_application()) {
                (Some(app), true) => app.label(),
                _ => streams[0].name.clone(),
            };
            self.sum.reset(streams.len(), self.filler.written_frames());
            self.report(TrackState::Capturing, shown_source(&self.source, &name));
            if self.source.is_application() {
                tracing::info!(track = %self.title, app = %name, instances = streams.len(), "application attached");
                if current_device.is_some() {
                    self.stats.device_switches += 1;
                }
                current_device = Some(name.clone());
                self.silence = SilenceWatch::new(Hns::now());
                self.next_root_scan = Hns::now() + Hns::from_millis(APP_RETRY_MS.into());
            } else if current_device.as_ref() != Some(&name) {
                tracing::info!(track = %self.title, device = %name, "audio device opened");
                if current_device.is_some() {
                    self.stats.device_switches += 1;
                    self.alert(
                        Severity::Info,
                        Localized::new("audio_device_changed")
                            .with("track", &self.title)
                            .with("device", &name),
                        format!(
                            "Track '{}': the capture now follows '{}'.",
                            self.title, name
                        ),
                    );
                }
                current_device = Some(name);
            }

            let mut handles = vec![self.stop.handle()];
            handles.extend(streams.iter().map(|stream| stream.event.as_handle()));
            let processes: Vec<HANDLE> = streams
                .iter()
                .filter_map(|stream| stream.process.as_ref().map(Waitable::handle))
                .collect();
            if processes.is_empty() && follows_default {
                handles.push(default_changed.handle());
            }
            handles.extend(processes);
            let stream_count = streams.len();
            let foreground_index = self.foreground.as_ref().map(|foreground| {
                handles.push(foreground.changed.handle());
                handles.len() - 1
            });
            let outcome = loop {
                match wait(&handles, SILENCE_WAKE_MS) {
                    Waited::Handle(0) => break Ok(Wake::Stop),
                    Waited::Handle(index) if index <= stream_count => {
                        if let Err(error) = self.drain_all(&streams, &mut buffer, &mut samples) {
                            break Err(error);
                        }
                    }
                    Waited::Handle(index) if Some(index) == foreground_index => {
                        if self.update_game() {
                            break Ok(Wake::Reopen);
                        }
                    }
                    Waited::Handle(_) => break Ok(Wake::Reopen),
                    Waited::Timeout => {
                        if let Err(error) = self.fill_silence() {
                            break Err(error);
                        }
                    }
                    Waited::Failed => {
                        break Err(EngineError::Audio("WASAPI wait failed".into()));
                    }
                }
                if self.source.is_application() {
                    self.check_app_silence();
                    if self.roots_changed() {
                        break Ok(Wake::Reopen);
                    }
                }
            };
            match outcome {
                Ok(Wake::Stop) => {
                    self.read_until_end(&streams, &mut buffer, &mut samples)?;
                    break;
                }
                Ok(Wake::Reopen) => {}
                Err(error @ EngineError::PcWasAsleep(_)) => return Err(error),
                Err(error) => {
                    drop(streams);
                    tracing::warn!(track = %self.title, %error, "audio stream interrupted");
                    if self.idle(&waits_for_device, Some(EXCLUSIVE_RETRY_MS))? {
                        break;
                    }
                }
            }
        }

        let end = Hns(self.end.load(Ordering::Relaxed));
        self.awake.check(end)?;
        self.filler.set_end(end);
        if !self.sum.is_empty() {
            self.sum.fill_until(end);
            self.drain_sum();
        }
        self.filler.fill_until(end, &mut self.filled);
        self.encode_filled(true)?;
        if let Mixing::Feed(bus, _) = &self.mixing {
            bus.close();
        }
        let packets = &self.packets;
        self.encoder.finish(&mut |packet| send(packets, packet))?;
        let mut stats = self.stats;
        stats.fill = self.filler.stats();
        stats.fill += self.sum.stats();
        tracing::info!(
            track = %self.title,
            packets = stats.packets,
            silence_ms = stats.fill.silence_frames * 1_000 / u64::from(SAMPLE_RATE),
            dropped_ms = stats.fill.dropped_frames * 1_000 / u64::from(SAMPLE_RATE),
            drift_corrections = stats.fill.drift_corrections,
            device_switches = stats.device_switches,
            peak = stats.peak,
            "audio track stopped"
        );
        Ok(stats)
    }

    fn drain_all(
        &mut self,
        streams: &[CaptureStream],
        buffer: &mut Vec<u8>,
        samples: &mut Vec<f32>,
    ) -> Result<()> {
        for (input, stream) in streams.iter().enumerate() {
            stream.drain(buffer, samples, |qpc, data| {
                self.on_packet(input, qpc, data)
            })?;
        }
        Ok(())
    }

    fn drain_sum(&mut self) {
        while let Some(start) = self.sum.take(&mut self.summed) {
            self.filler.push(start, &self.summed, &mut self.filled);
            self.summed.clear();
        }
    }

    fn roots_changed(&mut self) -> bool {
        let now = Hns::now();
        if now < self.next_root_scan {
            return false;
        }
        self.next_root_scan = now + Hns::from_millis(APP_RETRY_MS.into());
        let Some(app) = &self.app else {
            return false;
        };
        sources::recent_processes()
            .is_ok_and(|processes| open_roots(&processes, &app.exe_name) != app.pids)
    }

    fn read_until_end(
        &mut self,
        streams: &[CaptureStream],
        buffer: &mut Vec<u8>,
        samples: &mut Vec<f32>,
    ) -> Result<()> {
        let end = Hns(self.end.load(Ordering::Relaxed));
        self.filler.set_end(end);
        let deadline = end.max(Hns::now())
            + Hns::from_millis(END_GRACE_MS)
            + Hns((-self.sync_offset.0).max(0));
        let handles: Vec<HANDLE> = streams
            .iter()
            .map(|stream| stream.event.as_handle())
            .collect();
        while !self.filler.reached_end() {
            let remaining_ms = (deadline - Hns::now()).0 / 10_000;
            if remaining_ms <= 0 {
                break;
            }
            match wait(&handles, (remaining_ms as u32).min(SILENCE_WAKE_MS)) {
                Waited::Handle(_) => self.drain_all(streams, buffer, samples)?,
                Waited::Timeout => self.fill_silence()?,
                Waited::Failed => break,
            }
        }
        Ok(())
    }

    fn idle(&mut self, handles: &[HANDLE], timeout_ms: Option<u32>) -> Result<bool> {
        let deadline = timeout_ms.map(|ms| Hns::now() + Hns::from_millis(ms.into()));
        loop {
            let remaining_ms = deadline.map_or(SILENCE_WAKE_MS, |deadline| {
                ((deadline - Hns::now()).0 / 10_000).clamp(0, SILENCE_WAKE_MS.into()) as u32
            });
            match wait(handles, remaining_ms) {
                Waited::Handle(index) => return Ok(index == 0),
                Waited::Failed => return Ok(false),
                Waited::Timeout => self.fill_silence()?,
            }
            if deadline.is_some_and(|deadline| Hns::now() >= deadline) {
                return Ok(false);
            }
        }
    }

    fn fill_silence(&mut self) -> Result<()> {
        let now = Hns::now();
        self.awake.check(now)?;
        let horizon = silence_horizon(now, self.sync_offset);
        if self.sum.is_empty() {
            self.filler.fill_until(horizon, &mut self.filled);
        } else {
            self.sum.fill_until(horizon);
            self.drain_sum();
        }
        self.flush()
    }

    fn attach(&mut self) -> Option<AttachedApp> {
        self.update_game();
        if let AudioSource::Game(game) = &mut self.source
            && game.recheck(sources::is_running)
        {
            tracing::info!(track = %self.title, to = ?game.exe_name(), "the Game track follows the new game, the old one is closed");
        }
        let exe_name = match &self.source {
            AudioSource::Application { exe_name } => exe_name.clone(),
            AudioSource::Game(game) => game.exe_name()?.to_owned(),
            _ => return None,
        };
        let pids = open_roots(&sources::recent_processes().ok()?, &exe_name);
        if pids.is_empty() {
            return None;
        }
        self.app = Some(AttachedApp { exe_name, pids });
        self.app.clone()
    }

    fn watch_foreground(&self) -> Result<Option<ForegroundSignal>> {
        let AudioSource::Game(game) = &self.source else {
            return Ok(None);
        };
        if !game.follows_foreground() {
            return Ok(None);
        }
        let changed = Arc::new(Waitable::event()?);
        let (sender, windows) = bounded(FOREGROUND_QUEUE);
        let watch = ForegroundWatch::start({
            let changed = changed.clone();
            move |window| {
                sender.try_send(window).ok();
                changed.set();
            }
        })?;
        Ok(Some(ForegroundSignal {
            _watch: watch,
            changed,
            windows,
        }))
    }

    fn update_game(&mut self) -> bool {
        let (Some(foreground), AudioSource::Game(game)) = (&self.foreground, &mut self.source)
        else {
            return false;
        };
        let mut changed = false;
        for window in foreground.windows.try_iter() {
            let from = game.exe_name().map(str::to_owned);
            if game.on_foreground(&window, sources::is_running) {
                tracing::info!(track = %self.title, ?from, to = ?game.exe_name(), "the Game track follows the new game");
                changed = true;
            }
        }
        changed
    }

    fn check_app_silence(&mut self) {
        if self.silence.check_due(Hns::now()) {
            self.check_silent_track();
        }
    }

    fn check_silent_track(&mut self) {
        let Some(app) = &self.app else { return };
        let session_peak = sources::session_peak(&app.pids).unwrap_or(0.0);
        if !self.silence.should_alert(session_peak) {
            return;
        }
        self.stats.silent_alerts += 1;
        tracing::warn!(track = %self.title, app = %app.label(), session_peak, "application track is silent while the app plays sound");
        let message = format!(
            "Track '{}': {} plays sound but the track stays silent. Check that the app does not use an output in exclusive mode, then restart it.",
            self.title, app.exe_name
        );
        self.alert(
            Severity::Warning,
            Localized::new("app_track_silent")
                .with("track", &self.title)
                .with("app", &app.exe_name),
            message,
        );
        let source = self.reported.clone().and_then(|(_, source)| source);
        self.report(TrackState::Silent, source);
    }

    fn report(&mut self, state: TrackState, source: Option<String>) {
        let reported = Some((state, source.clone()));
        if self.reported == reported {
            return;
        }
        self.reported = reported;
        tell(
            &self.alerts,
            EngineEvent::TrackChanged {
                track: self.index,
                title: self.title.clone(),
                state,
                source,
            },
        );
    }

    fn on_packet(&mut self, input: usize, qpc: Hns, data: &mut [f32]) -> Result<()> {
        self.awake.check(qpc)?;
        self.stats.packets += 1;
        if data.iter().any(|sample| *sample != 0.0) {
            self.silence.on_signal(Hns::now());
            if let Some((TrackState::Silent, source)) = self.reported.clone() {
                self.report(TrackState::Capturing, source);
            }
        }
        let gain = self.gain();
        let mut peak = 0.0f32;
        for sample in data.iter_mut() {
            *sample *= gain;
            peak = peak.max(sample.abs());
        }
        self.stats.peak = self.stats.peak.max(peak);
        self.meter.record(peak);
        self.sum.push(input, qpc + self.sync_offset, data);
        self.drain_sum();
        self.flush()
    }

    fn flush(&mut self) -> Result<()> {
        self.encode_filled(false)
    }

    fn encode_filled(&mut self, last: bool) -> Result<()> {
        let written = self.filler.written_frames();
        match &mut self.mixing {
            Mixing::None => {}
            Mixing::Feed(bus, duplicates) => {
                let start = written - (self.filled.len() / CHANNELS) as i64;
                if self.source.is_one_of(duplicates) {
                    bus.push(start, &vec![0.0; self.filled.len()]);
                } else {
                    bus.push(start, &self.filled);
                }
            }
            Mixing::Mix(mix, ready) => {
                if last {
                    mix.take_all(&self.filled, written, ready, MIXDOWN_END_WAIT);
                } else {
                    mix.take_ready(&self.filled, written, ready);
                }
                std::mem::swap(&mut self.filled, ready);
                ready.clear();
                let peak = self
                    .filled
                    .iter()
                    .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
                self.meter.record(peak);
                self.stats.peak = self.stats.peak.max(peak);
            }
        }
        let packets = &self.packets;
        let result = self
            .encoder
            .encode(&self.filled, &mut |packet| send(packets, packet));
        self.filled.clear();
        result
    }

    fn direction(&self) -> Direction {
        match self.source {
            AudioSource::Microphone { .. } => Direction::Capture,
            _ => Direction::Render,
        }
    }

    fn device_id(&self) -> Option<&str> {
        match &self.source {
            AudioSource::SystemMix { device_id } | AudioSource::Microphone { device_id, .. } => {
                device_id.as_deref()
            }
            _ => None,
        }
    }

    fn gain(&self) -> f32 {
        match self.source {
            AudioSource::Microphone { gain_db, .. } => 10f32.powf(gain_db / 20.0),
            _ => 1.0,
        }
    }

    fn alert_unavailable(&self, error: &WasapiError, in_use: bool) {
        let reason = if in_use {
            Localized::new("device_in_exclusive_use")
        } else {
            Localized::new("no_audio_device").with("detail", error.to_string())
        };
        let message = if in_use {
            format!(
                "Track '{}': another application uses the device in exclusive mode. PalaClips tries again every second; turn off the exclusive mode of that application to record it.",
                self.title
            )
        } else {
            format!(
                "Track '{}': no audio device available ({error}). The track stays silent until it comes back.",
                self.title
            )
        };
        tracing::warn!(track = %self.title, %error, "audio device not available");
        self.alert(
            Severity::Warning,
            Localized::new("audio_device_unavailable")
                .with("track", &self.title)
                .with("reason", reason),
            message,
        );
    }

    fn alert(&self, severity: Severity, text: Localized, message: String) {
        tell(
            &self.alerts,
            EngineEvent::Alert {
                severity,
                text,
                message,
            },
        );
    }
}

struct CaptureStream {
    client: AudioClient,
    capture: AudioCaptureClient,
    event: Handle,
    name: String,
    process: Option<Waitable>,
}

impl CaptureStream {
    fn drain(
        &self,
        buffer: &mut Vec<u8>,
        samples: &mut Vec<f32>,
        mut on_packet: impl FnMut(Hns, &mut [f32]) -> Result<()>,
    ) -> Result<()> {
        while let Some(frames) = self
            .capture
            .get_next_packet_size()
            .map_err(audio_error)?
            .filter(|frames| *frames > 0)
        {
            buffer.resize(frames as usize * BYTES_PER_FRAME, 0);
            let (read, info) = self.capture.read_from_device(buffer).map_err(audio_error)?;
            let bytes = &buffer[..read as usize * BYTES_PER_FRAME];
            samples.clear();
            if info.flags.silent {
                samples.resize(bytes.len() / size_of::<f32>(), 0.0);
            } else {
                samples.extend(
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes(*b)),
                );
            }
            on_packet(Hns(info.timestamp as i64), samples)?;
        }
        Ok(())
    }
}

impl Drop for CaptureStream {
    fn drop(&mut self) {
        self.client.stop_stream().ok();
    }
}

fn shown_source(source: &AudioSource, name: &str) -> Option<String> {
    (*source != AudioSource::DesktopExceptPalaClips).then(|| name.to_owned())
}

fn open_stream(
    enumerator: &DeviceEnumerator,
    source: &AudioSource,
) -> std::result::Result<CaptureStream, WasapiError> {
    if *source == AudioSource::DesktopExceptPalaClips {
        let pid = std::process::id();
        let client = AudioClient::new_application_loopback_client(pid, false)?;
        return start_capture(client, format!("all but PalaClips (PID {pid})"), None);
    }
    let (direction, device_id) = match source {
        AudioSource::Microphone { device_id, .. } => (Direction::Capture, device_id),
        AudioSource::SystemMix { device_id } => (Direction::Render, device_id),
        AudioSource::DesktopExceptPalaClips
        | AudioSource::Application { .. }
        | AudioSource::Game(_)
        | AudioSource::TracksMix => (Direction::Render, &None),
    };
    let device = match device_id {
        Some(id) => enumerator.get_device(id)?,
        None => enumerator.get_default_device(&direction)?,
    };
    let name = device.get_friendlyname()?;
    start_capture(device.get_iaudioclient()?, name, None)
}

// The kept process list still names an app closed since: attaching it again would loop until the list is read again.
fn open_roots(processes: &[sources::Process], exe_name: &str) -> Vec<u32> {
    let open: Vec<_> = processes
        .iter()
        .filter(|p| p.exe_name.eq_ignore_ascii_case(exe_name) && !has_closed(p.pid))
        .cloned()
        .collect();
    sources::root_pids(&open, exe_name)
}

fn has_closed(pid: u32) -> bool {
    match Waitable::process(pid) {
        Ok(process) => matches!(wait(&[process.handle()], 0), Waited::Handle(_)),
        // Windows answers this for a PID nobody has anymore; a protected app gives another error.
        Err(error) => error.code() == ERROR_INVALID_PARAMETER.to_hresult(),
    }
}

fn open_app_streams(app: &AttachedApp) -> std::result::Result<Vec<CaptureStream>, WasapiError> {
    let mut streams = Vec::new();
    let mut failure = None;
    for &pid in &app.pids {
        match open_app_stream(&app.exe_name, pid) {
            Ok(stream) => streams.push(stream),
            Err(error) => {
                tracing::warn!(app = %app.exe_name, pid, %error, "app instance not captured");
                failure = Some(error);
            }
        }
    }
    match failure {
        Some(error) if streams.is_empty() => Err(error),
        _ => Ok(streams),
    }
}

fn open_app_stream(exe_name: &str, pid: u32) -> std::result::Result<CaptureStream, WasapiError> {
    let process = Waitable::process(pid).ok();
    let client = AudioClient::new_application_loopback_client(pid, true)?;
    start_capture(client, format!("{exe_name} (PID {pid})"), process)
}

fn start_capture(
    mut client: AudioClient,
    name: String,
    process: Option<Waitable>,
) -> std::result::Result<CaptureStream, WasapiError> {
    let format = WaveFormat::new(
        32,
        32,
        &SampleType::Float,
        SAMPLE_RATE as usize,
        CHANNELS,
        None,
    );
    client.initialize_client(
        &format,
        &Direction::Capture,
        &StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: BUFFER_DURATION_HNS,
        },
    )?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;
    Ok(CaptureStream {
        client,
        capture,
        event,
        name,
        process,
    })
}

fn is_device_in_use(error: &WasapiError) -> bool {
    matches!(error, WasapiError::Windows(error) if error.code() == AUDCLNT_E_DEVICE_IN_USE)
}

fn send(packets: &Sender<AVPacket>, packet: AVPacket) -> Result<()> {
    packets
        .send(packet)
        .map_err(|_| EngineError::Audio("nobody reads the audio packets anymore".into()))
}

fn silence_horizon(now: Hns, sync_offset: Hns) -> Hns {
    now + sync_offset - Hns::from_millis(SILENCE_LAG_MS)
}

enum Waited {
    Handle(usize),
    Timeout,
    Failed,
}

fn wait(handles: &[HANDLE], timeout_ms: u32) -> Waited {
    // SAFETY: every handle is a live event owned by the caller for the duration of the wait.
    let result = unsafe { WaitForMultipleObjects(handles, false, timeout_ms) };
    let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    if index < handles.len() {
        Waited::Handle(index)
    } else if result == WAIT_TIMEOUT {
        Waited::Timeout
    } else {
        Waited::Failed
    }
}

fn audio_error(error: WasapiError) -> EngineError {
    EngineError::Audio(error.to_string())
}

struct Waitable(HANDLE);

// SAFETY: Win32 event and process handles may be signaled and waited on from any thread.
unsafe impl Send for Waitable {}

// SAFETY: SetEvent and waits are thread-safe kernel operations on the same handle.
unsafe impl Sync for Waitable {}

impl Waitable {
    fn process(pid: u32) -> windows::core::Result<Self> {
        // SAFETY: SYNCHRONIZE only allows waiting for the process to exit; the handle is closed on Drop.
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.map(Self)
    }

    fn event() -> Result<Self> {
        // SAFETY: creates an unnamed auto-reset event with default security.
        unsafe { CreateEventW(None, false, false, None) }
            .map(Self)
            .map_err(|error| EngineError::Audio(error.message()))
    }

    fn set(&self) {
        // SAFETY: the handle stays valid until Drop.
        unsafe { SetEvent(self.0) }.ok();
    }

    fn handle(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Waitable {
    fn drop(&mut self) {
        // SAFETY: the handle was created by CreateEventW and is closed exactly once.
        unsafe { CloseHandle(self.0) }.ok();
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    const ORIGIN: Hns = Hns(5_000_000_000);
    const PACKET_FRAMES: i64 = 480;
    const SYSTEM_PID: u32 = 4;
    const NO_PID: u32 = u32::MAX - 3;

    fn push_packet(filler: &mut GapFiller, qpc: Hns, sync_offset: Hns, out: &mut Vec<f32>) {
        filler.push(
            qpc + sync_offset,
            &[0.5; PACKET_FRAMES as usize * CHANNELS],
            out,
        );
    }

    fn frame_at(qpc: Hns) -> i64 {
        (qpc - ORIGIN).to_samples(SAMPLE_RATE)
    }

    #[test]
    fn an_app_closed_since_the_process_list_was_read_is_not_attached_again() {
        let mut closed = std::process::Command::new("cmd")
            .args(["/c", "exit"])
            .spawn()
            .expect("cmd starts");
        closed.wait().expect("cmd ends");
        let (parent, child) = (closed.id(), std::process::id());
        let listed = [(parent, 0), (child, parent)].map(|(pid, parent_pid)| sources::Process {
            pid,
            parent_pid,
            exe_name: "game.exe".into(),
            created: None,
        });
        assert_eq!(sources::root_pids(&listed, "game.exe"), [parent]);
        assert_eq!(open_roots(&listed, "Game.exe"), [child]);
        assert!(has_closed(NO_PID));
        assert!(!has_closed(SYSTEM_PID));
    }

    fn alerts_over(watch: &mut SilenceWatch, start: Hns, seconds: i64, session_peak: f32) -> u32 {
        let mut alerts = 0;
        for tick in 0..seconds * 20 {
            let now = start + Hns::from_millis(tick * i64::from(SILENCE_WAKE_MS));
            if watch.check_due(now) && watch.should_alert(session_peak) {
                alerts += 1;
            }
        }
        alerts
    }

    fn not_running() -> AudioSource {
        AudioSource::Application {
            exe_name: "palaclips-not-running.exe".into(),
        }
    }

    fn track_that_slept(source: AudioSource) -> (AudioTrack, JoinHandle<usize>) {
        let spec = TrackSpec {
            source,
            title: "App".into(),
            sync_offset: Hns::ZERO,
            codec: AudioCodec::Aac,
            kbps: 128,
        };
        let before_the_sleep = Hns::now() - Hns::from_millis(60_000);
        let track = AudioTrack::start(1, spec, before_the_sleep, Mixdown::None).expect("track");
        let packets = track.packets().clone();
        (track, std::thread::spawn(move || packets.iter().count()))
    }

    #[test]
    fn a_track_that_slept_ends_instead_of_filling_the_sleep() {
        for source in [not_running(), AudioSource::DesktopExceptPalaClips] {
            let (track, packets) = track_that_slept(source);
            let deadline = Instant::now() + Duration::from_secs(10);
            while !packets.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            let ended_alone = packets.is_finished();
            let ended = track.stop(Hns::now());
            assert_eq!((ended_alone, packets.join().expect("packets")), (true, 0));
            assert!(
                matches!(ended, Err(EngineError::PcWasAsleep(_))),
                "{ended:?}"
            );
        }
    }

    #[test]
    fn a_track_that_slept_and_is_told_to_stop_does_not_fill_the_sleep() {
        let (track, packets) = track_that_slept(not_running());
        let ended = track.stop(Hns::now());
        assert_eq!(packets.join().expect("packets"), 0);
        assert!(
            matches!(ended, Err(EngineError::PcWasAsleep(_))),
            "{ended:?}"
        );
    }

    #[test]
    fn a_packet_from_after_a_sleep_ends_the_track_before_it_is_written() {
        let (packets, written) = crossbeam_channel::unbounded();
        let (alerts, _told) = bounded(ALERT_QUEUE);
        let mut worker = Worker {
            index: 1,
            meter: PeakMeter::default(),
            source: AudioSource::DesktopExceptPalaClips,
            title: "Desktop".into(),
            awake: AwakeWatch::new(ORIGIN),
            filler: GapFiller::new(ORIGIN),
            sum: StreamSum::new(ORIGIN),
            summed: Vec::new(),
            next_root_scan: Hns::ZERO,
            sync_offset: Hns::ZERO,
            stats: AudioTrackStats::default(),
            filled: Vec::new(),
            mixing: Mixing::None,
            encoder: SoundEncoder::open(AudioCodec::Aac, SAMPLE_RATE, CHANNELS, 128)
                .expect("encoder"),
            packets,
            alerts,
            stop: Arc::new(Waitable::event().expect("event")),
            end: Arc::new(AtomicI64::new(i64::MIN)),
            app: None,
            foreground: None,
            silence: SilenceWatch::default(),
            reported: None,
        };
        worker.sum.reset(1, 0);
        let heard = |worker: &mut Worker, at: Hns| {
            worker.on_packet(0, at, &mut [0.5; PACKET_FRAMES as usize * CHANNELS])
        };
        for tick in 0..200 {
            let at = ORIGIN + Hns::from_millis(tick * 10);
            heard(&mut worker, at).expect("awake");
        }
        let before = (worker.stats.packets, worker.filler.written_frames());
        let sent = written.try_iter().count();
        assert!(before.1 > 0 && sent > 0, "{before:?}, {sent} sent");

        let after = ORIGIN + Hns::from_millis(60_000);
        let slept = heard(&mut worker, after);
        assert!(
            matches!(slept, Err(EngineError::PcWasAsleep(_))),
            "{slept:?}"
        );
        let left = (worker.stats.packets, worker.filler.written_frames());
        assert_eq!(left, before);
        assert!(worker.filled.is_empty());
        assert_eq!(written.try_iter().count(), 0);
    }

    #[test]
    fn the_desktop_without_palaclips_shows_no_source_name() {
        let device = AudioSource::SystemMix { device_id: None };
        assert_eq!(
            shown_source(&device, "Speakers").as_deref(),
            Some("Speakers")
        );
        assert_eq!(
            shown_source(&AudioSource::DesktopExceptPalaClips, "internal"),
            None
        );
    }

    #[test]
    fn zero_track_with_a_loud_session_alerts_once() {
        let mut watch = SilenceWatch::new(ORIGIN);
        assert_eq!(alerts_over(&mut watch, ORIGIN, 2, 0.5), 0);
        assert_eq!(
            alerts_over(&mut watch, ORIGIN + Hns::from_millis(2_000), 60, 0.5),
            1
        );
    }

    #[test]
    fn zero_track_with_a_quiet_session_never_alerts() {
        let mut watch = SilenceWatch::new(ORIGIN);
        assert_eq!(alerts_over(&mut watch, ORIGIN, 60, SESSION_SIGNAL_PEAK), 0);
    }

    #[test]
    fn signal_on_the_track_rearms_the_alert() {
        let mut watch = SilenceWatch::new(ORIGIN);
        assert_eq!(alerts_over(&mut watch, ORIGIN, 10, 0.5), 1);
        let later = ORIGIN + Hns::from_millis(20_000);
        watch.on_signal(later);
        assert_eq!(alerts_over(&mut watch, later, 2, 0.5), 0);
        assert_eq!(
            alerts_over(&mut watch, later + Hns::from_millis(2_000), 10, 0.5),
            1
        );
    }

    #[test]
    fn silent_device_keeps_the_track_growing_and_resumes_without_trimming() {
        for sync_offset in [Hns::from_millis(-120), Hns(0), Hns::from_millis(450)] {
            let mut filler = GapFiller::new(ORIGIN);
            let mut out = Vec::new();
            let mut now = ORIGIN + Hns::from_millis(1_000);
            push_packet(
                &mut filler,
                now - Hns::from_millis(10),
                sync_offset,
                &mut out,
            );
            for _ in 0..200 {
                now = now + Hns::from_millis(SILENCE_WAKE_MS.into());
                filler.fill_until(silence_horizon(now, sync_offset), &mut out);
            }
            assert_eq!(
                filler.written_frames(),
                frame_at(now + sync_offset - Hns::from_millis(SILENCE_LAG_MS)),
                "{sync_offset:?}"
            );
            let resumed = now - Hns::from_millis(10);
            push_packet(&mut filler, resumed, sync_offset, &mut out);
            assert_eq!(filler.stats().dropped_frames, 0, "{sync_offset:?}");
            assert_eq!(
                filler.written_frames(),
                frame_at(resumed + sync_offset) + PACKET_FRAMES,
                "{sync_offset:?}"
            );
            assert_eq!(out.len() as i64, filler.written_frames() * CHANNELS as i64);
        }
    }
}

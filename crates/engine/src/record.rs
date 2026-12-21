use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::avformat::AVFormatContextInput;
use rsmpeg::avutil::AVRational;

use crate::clock::{HNS_PER_SECOND, Hns};
use crate::config::RecordSplit;
use crate::encode::{route_ffmpeg_logs, write_thumbnail};
use crate::error::{EngineError, Result};
use crate::events::{EngineEvent, Localized, SaveOrigin, Severity};
use crate::library::{STOP_FREE_BYTES, WARN_FREE_BYTES, disk_space};
use crate::mux::{Mp4Writer, MuxStream};
use crate::paths;
use crate::replay::{PacketReader, ReplayPacket, packet_data, share_packet};

const PREVIOUS_SEGMENT_GRACE: Hns = Hns::from_millis(3_000);
const SPACE_CHECK_INTERVAL: Hns = Hns::from_millis(2_000);

struct Removal {
    journal: PathBuf,
    file: PathBuf,
}

// The files still listed only because their journal could not be written.
static LATE_REMOVALS: Mutex<Vec<Removal>> = Mutex::new(Vec::new());

#[derive(Debug, Clone)]
pub struct Journal {
    path: PathBuf,
}

impl Journal {
    pub fn open_default() -> Result<Self> {
        Ok(Self::at(paths::recordings_journal()?))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn entries(&self) -> Result<Vec<(u32, PathBuf)>> {
        let mut late = LATE_REMOVALS.lock();
        let entries = self.read_without(&late)?;
        if late.iter().any(|removal| removal.journal == self.path)
            && let Err(error) = self.write_all(&entries, &mut late)
        {
            tracing::warn!(%error, "journal des enregistrements toujours bloqué");
        }
        Ok(entries)
    }

    fn read_without(&self, late: &[Removal]) -> Result<Vec<(u32, PathBuf)>> {
        let mut entries = self.read()?;
        entries.retain(|(_, path)| {
            !late
                .iter()
                .any(|removal| removal.journal == self.path && removal.file == *path)
        });
        Ok(entries)
    }

    fn write_all(&self, entries: &[(u32, PathBuf)], late: &mut Vec<Removal>) -> Result<()> {
        self.write(entries)?;
        late.retain(|removal| removal.journal != self.path);
        Ok(())
    }

    fn read(&self) -> Result<Vec<(u32, PathBuf)>> {
        let bytes = match std::fs::read(&self.path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            read => read?,
        };
        let parse = |line: &str| {
            let (pid, path) = line.split_once('\t')?;
            Some((pid.parse().ok()?, PathBuf::from(path)))
        };
        Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|line| {
                let entry = parse(line);
                if entry.is_none() {
                    tracing::warn!(line, "ligne illisible dans le journal des enregistrements");
                }
                entry
            })
            .collect())
    }

    fn write(&self, entries: &[(u32, PathBuf)]) -> Result<()> {
        if entries.is_empty() {
            match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => return Ok(()),
            }
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text: String = entries
            .iter()
            .map(|(pid, path)| format!("{pid}\t{}\n", path.display()))
            .collect();
        std::fs::write(&self.path, text)?;
        Ok(())
    }

    pub fn add(&self, file: &Path) -> Result<()> {
        let mut late = LATE_REMOVALS.lock();
        let mut entries = self.read_without(&late)?;
        entries.push((std::process::id(), file.to_path_buf()));
        self.write_all(&entries, &mut late)
    }

    pub fn remove(&self, file: &Path) -> Result<()> {
        let mut late = LATE_REMOVALS.lock();
        late.push(Removal {
            journal: self.path.clone(),
            file: file.to_path_buf(),
        });
        let entries = self.read_without(&late)?;
        self.write_all(&entries, &mut late)
    }
}

fn process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    // SAFETY: SYNCHRONIZE only allows waiting on the process; the handle is closed below.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return false;
    };
    // SAFETY: `handle` was just opened and is still valid.
    let alive = unsafe { WaitForSingleObject(handle, 0) } == WAIT_TIMEOUT;
    // SAFETY: `handle` is owned here and closed once.
    unsafe { CloseHandle(handle) }.ok();
    alive
}

pub fn finalize(path: &Path) -> Result<()> {
    route_ffmpeg_logs();
    let url = CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| EngineError::Mux("chemin de fichier invalide".into()))?;
    let mut input =
        AVFormatContextInput::open(&url).map_err(|error| EngineError::Mux(error.to_string()))?;
    let specs: Vec<MuxStream> = input
        .streams()
        .iter()
        .map(|stream| MuxStream {
            codec_parameters: stream.codecpar().clone(),
            time_base: stream.time_base,
            frame_rate: (stream.avg_frame_rate.num > 0 && stream.avg_frame_rate.den > 0)
                .then(|| (stream.avg_frame_rate.num / stream.avg_frame_rate.den) as u32),
            title: crate::library::stream_title(stream),
        })
        .collect();
    let finished = path.with_extension("recovering.mp4");
    let mut writer = Mp4Writer::create(&finished, &specs)?;
    let copied = (|| {
        while let Some(packet) = input
            .read_packet()
            .map_err(|error| EngineError::Mux(error.to_string()))?
        {
            let stream = packet.stream_index as usize;
            writer.write(stream, packet)?;
        }
        writer.finish()
    })();
    drop(input);
    let replaced = copied.and_then(|()| Ok(std::fs::rename(&finished, path)?));
    if replaced.is_err() {
        std::fs::remove_file(&finished).ok();
    }
    replaced
}

fn is_gone(path: &Path, error: &std::io::Error) -> bool {
    let drive_is_there = || path.ancestors().last().is_some_and(Path::is_dir);
    error.kind() == std::io::ErrorKind::NotFound && drive_is_there()
}

fn recover(path: &Path) -> Result<bool> {
    match std::fs::metadata(path) {
        Err(error) if is_gone(path, &error) => {
            tracing::warn!(path = %path.display(), "enregistrement interrompu introuvable, oublié");
            Ok(false)
        }
        Err(error) => Err(error.into()),
        Ok(meta) if meta.len() == 0 => {
            tracing::warn!(path = %path.display(), "enregistrement interrompu vide, supprimé");
            std::fs::remove_file(path)?;
            Ok(false)
        }
        Ok(_) => finalize(path).map(|()| true),
    }
}

// One alert for all: the app only keeps the last one of each code.
fn announce_failures(failed: &[(String, EngineError)], events: &Sender<EngineEvent>) {
    let names: Vec<&str> = failed.iter().map(|(name, _)| name.as_str()).collect();
    let names = names.join(", ");
    let message = format!("Enregistrement interrompu non récupéré : {names}.");
    let text = match failed {
        [] => return,
        [(name, error)] => Localized::new("recording_not_recovered")
            .with("name", name)
            .with("reason", error.localized()),
        _ => Localized::new("recordings_not_recovered").with("names", names),
    };
    events
        .try_send(EngineEvent::Alert {
            severity: Severity::Warning,
            message,
            text,
        })
        .ok();
}

pub fn recover_interrupted(journal: &Journal, events: &Sender<EngineEvent>) {
    let entries = match journal.entries() {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(%error, "journal des enregistrements illisible");
            events
                .try_send(EngineEvent::Alert {
                    severity: Severity::Warning,
                    message: format!("Journal des enregistrements illisible : {error}."),
                    text: Localized::new("recordings_unreadable").with("reason", error.localized()),
                })
                .ok();
            return;
        }
    };
    let mut failed = Vec::new();
    for (pid, path) in entries {
        if process_alive(pid) {
            continue;
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match recover(&path) {
            Ok(recovered) => {
                journal.remove(&path).ok();
                if recovered {
                    tracing::info!(path = %path.display(), "enregistrement interrompu récupéré");
                    events
                        .try_send(EngineEvent::Alert {
                            severity: Severity::Info,
                            message: format!("Enregistrement interrompu récupéré : {name}."),
                            text: Localized::new("recording_recovered").with("name", name),
                        })
                        .ok();
                }
            }
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "enregistrement interrompu non récupéré");
                failed.push((name, error));
            }
        }
    }
    announce_failures(&failed, events);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Current,
    Previous,
    Both,
}

#[derive(Debug)]
pub struct Splitter {
    split: RecordSplit,
    audio_packet: Hns,
    start: Hns,
    bytes: u64,
    reached: Option<Vec<bool>>,
}

impl Splitter {
    pub fn new(split: RecordSplit, audio_packet: Hns, start: Hns) -> Self {
        Self {
            split,
            audio_packet,
            start,
            bytes: 0,
            reached: None,
        }
    }

    pub fn splits_at(&self, stream: usize, pts: Hns, keyframe: bool) -> bool {
        if stream != 0 || !keyframe || pts <= self.start {
            return false;
        }
        match self.split {
            RecordSplit::Never => false,
            RecordSplit::Duration { minutes } => {
                pts - self.start >= Hns(i64::from(minutes) * 60 * HNS_PER_SECOND)
            }
            RecordSplit::Size { megabytes } => self.bytes >= u64::from(megabytes) * 1_000_000,
        }
    }

    pub fn begin(&mut self, start: Hns, audio_streams: usize) {
        self.start = start;
        self.bytes = 0;
        self.reached = Some(vec![false; audio_streams]);
    }

    pub fn route(&mut self, stream: usize, pts: Hns) -> Route {
        let Some(reached) = self.reached.as_mut() else {
            return Route::Current;
        };
        if stream == 0 {
            return Route::Current;
        }
        if pts < self.start - self.audio_packet {
            return Route::Previous;
        }
        if pts < self.start {
            return Route::Both;
        }
        if let Some(flag) = reached.get_mut(stream - 1) {
            *flag = true;
        }
        Route::Current
    }

    pub fn previous_done(&self, newest_video: Hns) -> bool {
        self.reached
            .as_ref()
            .is_some_and(|reached| reached.iter().all(|flag| *flag))
            || newest_video - self.start > PREVIOUS_SEGMENT_GRACE
    }

    pub fn close_previous(&mut self) {
        self.reached = None;
    }

    pub fn has_previous(&self) -> bool {
        self.reached.is_some()
    }

    pub fn written(&mut self, bytes: u64) {
        self.bytes += bytes;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    Recording,
    Replay,
}

#[derive(Debug, Clone)]
pub struct RecordTarget {
    pub root: PathBuf,
    pub game: String,
    pub split: RecordSplit,
    pub kind: RecordKind,
}

#[derive(Debug, Clone)]
pub struct RecordLayout {
    pub specs: Vec<MuxStream>,
    pub time_bases: Vec<AVRational>,
    pub frame: Hns,
    pub audio_packet: Hns,
}

struct Segment {
    writer: Mp4Writer,
    path: PathBuf,
    start: Hns,
    newest_video: Hns,
    last_keyframe: Option<AVPacket>,
}

impl Segment {
    fn open(
        target: &RecordTarget,
        layout: &RecordLayout,
        journal: &Journal,
        start: Hns,
    ) -> Result<Self> {
        let stamp = paths::local_timestamp();
        let path = match target.kind {
            RecordKind::Recording => paths::recording_path(&target.root, &target.game, &stamp),
            RecordKind::Replay => paths::replay_clip_path(&target.root, &target.game, &stamp),
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        journal.add(&path)?;
        let writer = Mp4Writer::create_fragmented(&path, &layout.specs)?;
        tracing::info!(path = %path.display(), "enregistrement : nouveau fichier");
        Ok(Self {
            writer,
            path,
            start,
            newest_video: start,
            last_keyframe: None,
        })
    }

    fn write(
        &mut self,
        layout: &RecordLayout,
        stream: usize,
        pts: Hns,
        keyframe: bool,
        mut packet: AVPacket,
    ) -> Result<()> {
        if stream == 0 {
            self.newest_video = self.newest_video.max(pts);
            if keyframe {
                self.last_keyframe = Some(share_packet(&packet)?);
            }
        }
        let base = layout.time_bases[stream];
        let shift = self
            .start
            .to_timebase(i64::from(base.num), i64::from(base.den));
        packet.set_pts(packet.pts - shift);
        packet.set_dts(packet.dts - shift);
        self.writer.write(stream, packet)
    }

    fn finish(
        self,
        layout: &RecordLayout,
        journal: &Journal,
        kind: RecordKind,
    ) -> Result<EngineEvent> {
        self.writer.finish()?;
        if let Err(error) = journal.remove(&self.path) {
            tracing::warn!(%error, path = %self.path.display(), "enregistrement terminé encore dans le journal");
        }
        let duration = self.newest_video + layout.frame - self.start;
        let thumbnail = self.last_keyframe.and_then(|keyframe| {
            let path = paths::thumbnail_path(&self.path).ok()?;
            match write_thumbnail(&layout.specs[0].codec_parameters, &keyframe, &path) {
                Ok(()) => Some(path.to_string_lossy().into_owned()),
                Err(error) => {
                    tracing::warn!(%error, "miniature de l'enregistrement impossible");
                    None
                }
            }
        });
        tracing::info!(
            path = %self.path.display(),
            duration_s = duration.as_secs_f64(),
            "enregistrement terminé"
        );
        Ok(EngineEvent::ClipSaved {
            path: self.path.to_string_lossy().into_owned(),
            duration_secs: duration.as_secs_f64(),
            save_latency_ms: 0,
            thumbnail,
            origin: match kind {
                RecordKind::Recording => SaveOrigin::Recording,
                RecordKind::Replay => SaveOrigin::PostRoll,
            },
        })
    }
}

struct Writer {
    target: RecordTarget,
    layout: RecordLayout,
    journal: Journal,
    splitter: Splitter,
    current: Segment,
    previous: Option<Segment>,
    bytes: Arc<AtomicU64>,
    events: Sender<EngineEvent>,
    next_space_check: Hns,
    warned_space: bool,
}

impl Writer {
    fn check_space(&mut self, pts: Hns) -> Result<()> {
        if pts < self.next_space_check {
            return Ok(());
        }
        self.next_space_check = pts + SPACE_CHECK_INTERVAL;
        let free = disk_space(&self.target.root)?.free_bytes;
        if free < STOP_FREE_BYTES {
            return Err(EngineError::DiskFull);
        }
        if free < WARN_FREE_BYTES && !self.warned_space {
            self.warned_space = true;
            let free_mb = free / 1_000_000;
            self.events
                .try_send(EngineEvent::Alert {
                    severity: Severity::Warning,
                    text: Localized::new("disk_almost_full").with("free_mb", free_mb),
                    message: format!("Disque presque plein : {free_mb} Mo libres."),
                })
                .ok();
        }
        Ok(())
    }

    fn push(&mut self, stream: usize, pts: Hns, keyframe: bool, packet: AVPacket) -> Result<()> {
        if stream > 0
            && self.previous.is_none()
            && pts < self.current.start - self.layout.audio_packet
        {
            return Ok(());
        }
        if stream == 0 && keyframe {
            self.check_space(pts)?;
        }
        if self.splitter.splits_at(stream, pts, keyframe) {
            self.close_previous()?;
            let next = Segment::open(&self.target, &self.layout, &self.journal, pts)?;
            self.previous = Some(std::mem::replace(&mut self.current, next));
            self.splitter.begin(pts, self.layout.specs.len() - 1);
        }
        let size = packet_data(&packet).len() as u64;
        match self.splitter.route(stream, pts) {
            Route::Current => self
                .current
                .write(&self.layout, stream, pts, keyframe, packet)?,
            Route::Previous => {
                if let Some(previous) = self.previous.as_mut() {
                    previous.write(&self.layout, stream, pts, keyframe, packet)?;
                }
            }
            Route::Both => {
                if let Some(previous) = self.previous.as_mut() {
                    previous.write(&self.layout, stream, pts, keyframe, share_packet(&packet)?)?;
                }
                self.current
                    .write(&self.layout, stream, pts, keyframe, packet)?;
            }
        }
        self.splitter.written(size);
        self.bytes.fetch_add(size, Ordering::Relaxed);
        if self.splitter.has_previous() && self.splitter.previous_done(self.current.newest_video) {
            self.close_previous()?;
        }
        Ok(())
    }

    fn close_previous(&mut self) -> Result<()> {
        self.splitter.close_previous();
        if let Some(previous) = self.previous.take() {
            let event = previous.finish(&self.layout, &self.journal, self.target.kind)?;
            self.events.try_send(event).ok();
        }
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        let previous = self.close_previous();
        let event = self
            .current
            .finish(&self.layout, &self.journal, self.target.kind)?;
        self.events.try_send(event).ok();
        previous
    }
}

pub struct LivePacket {
    pub stream: usize,
    pub pts: Hns,
    pub keyframe: bool,
    pub packet: AVPacket,
}

impl std::fmt::Debug for LivePacket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LivePacket")
            .field("stream", &self.stream)
            .field("pts", &self.pts)
            .finish_non_exhaustive()
    }
}

pub struct Recorder {
    packets: Option<Sender<LivePacket>>,
    thread: Option<JoinHandle<()>>,
    started: std::time::Instant,
    bytes: Arc<AtomicU64>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl Recorder {
    pub fn start(
        target: RecordTarget,
        layout: RecordLayout,
        start: Hns,
        backlog: Vec<(Hns, usize, ReplayPacket)>,
        events: Sender<EngineEvent>,
    ) -> Result<Self> {
        let journal = Journal::open_default()?;
        let kind = target.kind;
        let current = Segment::open(&target, &layout, &journal, start)?;
        let bytes = Arc::new(AtomicU64::new(0));
        let writer = Writer {
            splitter: Splitter::new(target.split, layout.audio_packet, start),
            target,
            layout,
            journal,
            current,
            previous: None,
            bytes: bytes.clone(),
            events: events.clone(),
            next_space_check: start,
            warned_space: false,
        };
        let (packets, live) = unbounded();
        let thread = std::thread::Builder::new()
            .name("palaclips-record".into())
            .spawn(move || {
                if let Err(error) = write_all(writer, backlog, &live) {
                    tracing::error!(%error, ?kind, "écriture interrompue");
                    let (code, message) = match kind {
                        RecordKind::Recording => (
                            "recording_failed",
                            format!("Enregistrement arrêté : {error}."),
                        ),
                        RecordKind::Replay => (
                            "clip_cut_short",
                            format!("Clip arrêté avant la fin : {error}. Le début est gardé."),
                        ),
                    };
                    events
                        .try_send(EngineEvent::Alert {
                            severity: Severity::Error,
                            text: Localized::new(code).with("reason", error.localized()),
                            message,
                        })
                        .ok();
                }
            })?;
        Ok(Self {
            packets: Some(packets),
            thread: Some(thread),
            started: std::time::Instant::now(),
            bytes,
        })
    }

    pub fn send(&self, packet: LivePacket) {
        if let Some(packets) = &self.packets {
            packets.send(packet).ok();
        }
    }

    pub fn is_running(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }

    pub fn stats(&self) -> EngineEvent {
        EngineEvent::RecordingStats {
            elapsed_secs: self.started.elapsed().as_secs_f64(),
            bytes: self.bytes.load(Ordering::Relaxed),
        }
    }

    pub fn stop(mut self) {
        self.packets.take();
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

fn write_all(
    mut writer: Writer,
    backlog: Vec<(Hns, usize, ReplayPacket)>,
    live: &Receiver<LivePacket>,
) -> Result<()> {
    let written = (|| {
        let mut reader = PacketReader::default();
        for (pts, stream, packet) in backlog {
            let keyframe = stream == 0 && crate::replay::TimedPacket::is_keyframe(&packet);
            let packet = reader.read(packet)?;
            writer.push(stream, pts, keyframe, packet)?;
        }
        for item in live {
            writer.push(item.stream, item.pts, item.keyframe, item.packet)?;
        }
        Ok(())
    })();
    let finished = writer.finish();
    written.and(finished)
}

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use rsmpeg::ffi;
use serde::{Deserialize, Serialize};

use super::WHOLE_SLACK_SECS;
use super::compress_audio::{AudioSelection, audio_layout};
use super::export::{ExportRequest, MIN_EXPORT_SECS, copy_whole, partial_path, publish};
use super::losses::Losses;
use super::streams::{Streams, UNKNOWN_FPS};
use crate::config::VideoCodec;
use crate::decode::open_input;
use crate::encode::EncoderInfo;
use crate::error::{EngineError, Result};

const SIZE_MARGIN: f64 = 0.97;
const CONTAINER_SHARE: f64 = 0.01;
const CONTAINER_FIXED_BYTES: f64 = 65_536.0;
const MAX_ATTEMPTS: u32 = 3;
const RETRY_EXTRA: f64 = 1.1;
pub const MIN_VIDEO_KBPS: u32 = 100;
const MAX_FPS: u32 = 60;
const LOW_FPS: u32 = 30;
const HEIGHTS: [u32; 4] = [1440, 1080, 720, 480];
const SHARP_HEIGHT: u32 = 720;
const GOOD_BPP: f64 = 0.10;
const FAIR_BPP: f64 = 0.07;
const AV1_BPP_SCALE: f64 = 0.7;
const AUDIO_TIERS: [(f64, u32); 2] = [(3_000.0, 128), (1_000.0, 96)];
const AUDIO_FLOOR_KBPS: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressCodec {
    H264,
    Av1,
}

impl CompressCodec {
    fn video_codec(self) -> VideoCodec {
        match self {
            Self::H264 => VideoCodec::H264,
            Self::Av1 => VideoCodec::Av1,
        }
    }

    fn bpp_scale(self) -> f64 {
        match self {
            Self::H264 => 1.0,
            Self::Av1 => AV1_BPP_SCALE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceInfo {
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub hdr: bool,
    pub audio_tracks: Vec<String>,
    pub size_bytes: u64,
}

impl SourceInfo {
    pub fn part(&self, start_secs: f64, end_secs: Option<f64>) -> (f64, f64) {
        let end = end_secs
            .unwrap_or(self.duration_secs)
            .min(self.duration_secs)
            .max(0.0);
        (start_secs.clamp(0.0, end), end)
    }

    pub fn width_at(&self, height: u32) -> u32 {
        even(f64::from(height) * f64::from(self.width) / f64::from(self.height.max(1)))
    }

    pub fn rates(&self) -> Vec<u32> {
        let own = (self.fps.round() as u32).clamp(1, MAX_FPS);
        if own > LOW_FPS {
            vec![own, LOW_FPS]
        } else {
            vec![own]
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Good,
    Fair,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompressPlan {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub audio_tracks: usize,
    #[serde(default)]
    pub copy_bytes: Option<u64>,
}

impl CompressPlan {
    pub fn quality(&self, codec: CompressCodec) -> Quality {
        if self.copy_bytes.is_some() {
            return Quality::Good;
        }
        let pixels = f64::from(self.width) * f64::from(self.height) * f64::from(self.fps.max(1));
        let bpp = f64::from(self.video_kbps) * 1_000.0 / pixels / codec.bpp_scale();
        if bpp >= GOOD_BPP {
            Quality::Good
        } else if bpp >= FAIR_BPP {
            Quality::Fair
        } else {
            Quality::Low
        }
    }

    pub fn estimated_bytes(&self, duration_secs: f64) -> u64 {
        if let Some(bytes) = self.copy_bytes {
            return bytes;
        }
        let kbps =
            f64::from(self.video_kbps) + f64::from(self.audio_kbps) * self.audio_tracks as f64;
        let payload = kbps * 1_000.0 / 8.0 * duration_secs;
        (payload * (1.0 + CONTAINER_SHARE) + CONTAINER_FIXED_BYTES) as u64
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CompressRequest {
    pub source: PathBuf,
    pub output: PathBuf,
    pub target_bytes: u64,
    pub codec: CompressCodec,
    pub all_tracks: bool,
    #[serde(default)]
    pub audio: Option<AudioSelection>,
    #[serde(default)]
    pub start_secs: f64,
    #[serde(default)]
    pub end_secs: Option<f64>,
    pub plan: CompressPlan,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompressResult {
    pub path: String,
    pub bytes: u64,
    pub attempts: u32,
    pub plan: CompressPlan,
    pub losses: Losses,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CompressProgress {
    pub attempt: u32,
    pub fraction: f64,
}

fn budget_kbps(target_bytes: u64, duration_secs: f64) -> f64 {
    let target = target_bytes as f64;
    let usable = target * SIZE_MARGIN - target * CONTAINER_SHARE - CONTAINER_FIXED_BYTES;
    usable.max(0.0) * 8.0 / duration_secs.max(0.1) / 1_000.0
}

fn audio_kbps_for(total_kbps: f64) -> u32 {
    AUDIO_TIERS
        .iter()
        .find(|(floor, _)| total_kbps >= *floor)
        .map_or(AUDIO_FLOOR_KBPS, |(_, kbps)| *kbps)
}

fn even(value: f64) -> u32 {
    ((value / 2.0).round() as u32 * 2).max(2)
}

fn bpp(source: &SourceInfo, height: u32, fps: u32, video_kbps: u32) -> f64 {
    let pixels = f64::from(source.width_at(height)) * f64::from(height) * f64::from(fps.max(1));
    f64::from(video_kbps) * 1_000.0 / pixels
}

fn size_and_fps(source: &SourceInfo, video_kbps: u32, codec: CompressCodec) -> (u32, u32) {
    let scale = codec.bpp_scale();
    let mut heights: Vec<u32> = std::iter::once(source.height)
        .chain(HEIGHTS)
        .filter(|height| *height <= source.height)
        .collect();
    heights.dedup();
    let sharp: Vec<u32> = heights
        .iter()
        .copied()
        .filter(|h| *h >= SHARP_HEIGHT)
        .collect();
    let rates = source.rates();
    for fps in &rates {
        if let Some(height) = sharp
            .iter()
            .find(|height| bpp(source, **height, *fps, video_kbps) >= GOOD_BPP * scale)
        {
            return (*height, *fps);
        }
        if let Some(lowest) = sharp.last()
            && bpp(source, *lowest, *fps, video_kbps) >= FAIR_BPP * scale
        {
            return (*lowest, *fps);
        }
    }
    let fps = rates.last().copied().unwrap_or(LOW_FPS);
    (heights.last().copied().unwrap_or(source.height), fps)
}

pub fn plan(
    source: &SourceInfo,
    target_bytes: u64,
    codec: CompressCodec,
    all_tracks: bool,
    audio: Option<&AudioSelection>,
    duration_secs: f64,
) -> Result<CompressPlan> {
    let tracks = audio_layout(source.audio_tracks.len(), all_tracks, audio).len();
    let total = budget_kbps(target_bytes, duration_secs);
    let audio_kbps = if tracks == 0 {
        0
    } else {
        let best = audio_kbps_for(total);
        AUDIO_TIERS
            .iter()
            .map(|(_, kbps)| *kbps)
            .chain([AUDIO_FLOOR_KBPS])
            .filter(|kbps| *kbps <= best)
            .find(|kbps| total - f64::from(*kbps) * tracks as f64 >= f64::from(MIN_VIDEO_KBPS))
            .unwrap_or(AUDIO_FLOOR_KBPS)
    };
    let video = total - f64::from(audio_kbps) * tracks as f64;
    if video < f64::from(MIN_VIDEO_KBPS) {
        return Err(EngineError::TargetTooSmall {
            min_mb: minimum_mb(duration_secs, tracks),
        });
    }
    let source_kbps = source.size_bytes as f64 * 8.0 / source.duration_secs.max(0.1) / 1_000.0;
    let video_kbps = video.min(source_kbps.max(f64::from(MIN_VIDEO_KBPS))) as u32;
    let whole = duration_secs >= source.duration_secs - WHOLE_SLACK_SECS;
    if whole && audio.is_none() && source.size_bytes <= target_bytes {
        return Ok(CompressPlan {
            width: source.width,
            height: source.height,
            fps: (source.fps.round() as u32).max(1),
            video_kbps: source_kbps as u32,
            audio_kbps: 0,
            audio_tracks: tracks,
            copy_bytes: Some(source.size_bytes),
        });
    }
    let (height, fps) = size_and_fps(source, video_kbps, codec);
    Ok(CompressPlan {
        width: source.width_at(height),
        height,
        fps,
        video_kbps,
        audio_kbps,
        audio_tracks: tracks,
        copy_bytes: None,
    })
}

fn minimum_mb(duration_secs: f64, tracks: usize) -> u64 {
    let kbps = f64::from(MIN_VIDEO_KBPS) + f64::from(AUDIO_FLOOR_KBPS) * tracks as f64;
    let bytes = (kbps * 1_000.0 / 8.0 * duration_secs + CONTAINER_FIXED_BYTES)
        / (SIZE_MARGIN - CONTAINER_SHARE);
    (bytes / 1_000_000.0).ceil() as u64
}

fn retried_kbps(plan: &CompressPlan, written: u64, target: u64, duration_secs: f64) -> u32 {
    let excess_bytes = written as f64 - target as f64 * SIZE_MARGIN;
    let cut = excess_bytes.max(0.0) * 8.0 / duration_secs.max(0.1) / 1_000.0 * RETRY_EXTRA;
    (f64::from(plan.video_kbps) - cut).max(0.0) as u32
}

pub fn compressed_name(source: &Path, target_bytes: u64) -> PathBuf {
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = source.parent().unwrap_or(Path::new(""));
    let label = format!("{}MB", target_bytes / 1_000_000);
    let mut path = dir.join(format!("{stem}_{label}.mp4"));
    let mut index = 2;
    while path.exists() || partial_path(&path).exists() {
        path = dir.join(format!("{stem}_{label}_{index}.mp4"));
        index += 1;
    }
    path
}

fn is_hdr(transfer: ffi::AVColorTransferCharacteristic) -> bool {
    transfer == ffi::AVCOL_TRC_SMPTE2084 || transfer == ffi::AVCOL_TRC_ARIB_STD_B67
}

pub fn probe_source(path: &Path) -> Result<SourceInfo> {
    if !path.is_file() {
        return Err(EngineError::FileMissing);
    }
    let input = open_input(path).map_err(|_| EngineError::NotAVideo)?;
    let streams = Streams::of(&input);
    let parameters = &streams.video()?.parameters;
    if parameters.width <= 0
        || parameters.height <= 0
        || streams.duration_secs.is_nan()
        || streams.duration_secs <= 0.0
        || rsmpeg::avcodec::AVCodec::find_decoder(parameters.codec_id).is_none()
    {
        return Err(EngineError::NotAVideo);
    }
    Ok(SourceInfo {
        duration_secs: streams.duration_secs,
        width: parameters.width as u32,
        height: parameters.height as u32,
        fps: streams.fps().unwrap_or(UNKNOWN_FPS),
        hdr: is_hdr(parameters.color_trc),
        audio_tracks: streams.titles(),
        size_bytes: std::fs::metadata(path)?.len(),
    })
}

struct Job<'a> {
    request: &'a CompressRequest,
    encoders: &'a [EncoderInfo],
    cancel: &'a AtomicBool,
    source: SourceInfo,
    start: f64,
    end: f64,
    partial: PathBuf,
}

pub fn compress(
    request: &CompressRequest,
    encoders: &[EncoderInfo],
    progress: &mut dyn FnMut(CompressProgress),
    cancel: &AtomicBool,
) -> Result<CompressResult> {
    lower_thread_priority();
    let source = probe_source(&request.source)?;
    let (start, end) = source.part(request.start_secs, request.end_secs);
    if end - start < MIN_EXPORT_SECS {
        return Err(EngineError::ExportTooShort);
    }
    let partial = partial_path(&request.output);
    if let Some(dir) = partial.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let job = Job {
        request,
        encoders,
        cancel,
        source,
        start,
        end,
        partial,
    };
    let written = job.write(progress);
    if written.is_err() {
        std::fs::remove_file(&job.partial).ok();
    }
    written
}

impl Job<'_> {
    fn write(&self, progress: &mut dyn FnMut(CompressProgress)) -> Result<CompressResult> {
        let mut plan = self.request.plan.clone();
        if plan.copy_bytes.is_some() {
            if self.request.audio.is_none() {
                match self.copy(progress) {
                    Ok(losses) if self.fits()? => return self.publish(0, plan, losses),
                    Ok(_) => tracing::info!("copie au-dessus de la cible, réencodage"),
                    Err(EngineError::ExportCancelled) => {
                        return Err(EngineError::CompressCancelled);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "copie sans réencodage impossible, réencodage");
                    }
                }
            }
            plan = self.reencoded_plan()?;
        }
        for attempt in 1..=MAX_ATTEMPTS {
            let losses = Encode::open(self, &plan)?.run(
                &mut |fraction| progress(CompressProgress { attempt, fraction }),
                self.cancel,
            )?;
            if self.fits()? {
                return self.publish(attempt, plan, losses);
            }
            let written = self.written()?;
            tracing::info!(attempt, written, ?plan, "compression au-dessus de la cible");
            let duration = self.end - self.start;
            plan.video_kbps = retried_kbps(&plan, written, self.request.target_bytes, duration);
            if plan.video_kbps < MIN_VIDEO_KBPS {
                break;
            }
        }
        Err(EngineError::OverTarget)
    }

    fn copy(&self, progress: &mut dyn FnMut(CompressProgress)) -> Result<Losses> {
        let kept = audio_layout(
            self.source.audio_tracks.len(),
            self.request.all_tracks,
            None,
        );
        let whole = ExportRequest {
            source: self.request.source.clone(),
            output: self.request.output.clone(),
            start_secs: 0.0,
            end_secs: self.source.duration_secs,
            precise: false,
            tracks: (0..kept.len()).collect(),
            gains: Vec::new(),
            mix: false,
            mix_title: String::new(),
            mix_kbps: 0,
        };
        let mut tell = |fraction| {
            progress(CompressProgress {
                attempt: 1,
                fraction,
            });
        };
        copy_whole(&whole, &self.partial, &mut tell, self.cancel)
    }

    fn written(&self) -> Result<u64> {
        Ok(std::fs::metadata(&self.partial)?.len())
    }

    fn fits(&self) -> Result<bool> {
        Ok(self.written()? <= self.request.target_bytes)
    }

    fn publish(&self, attempts: u32, plan: CompressPlan, losses: Losses) -> Result<CompressResult> {
        let bytes = self.written()?;
        publish(&self.partial, &self.request.output)?;
        tracing::info!(attempts, bytes, ?plan, "compression terminée");
        // Without an asked end, the images of a file may stop well before its sound.
        let asked_end = self.request.end_secs.is_some();
        let losses = Losses {
            missing_secs: losses.missing_secs.filter(|_| asked_end),
            ..losses
        };
        losses.log(&self.request.source);
        Ok(CompressResult {
            path: self.request.output.to_string_lossy().into_owned(),
            bytes,
            attempts,
            plan,
            losses,
        })
    }

    fn reencoded_plan(&self) -> Result<CompressPlan> {
        let reencoded = SourceInfo {
            size_bytes: self.source.size_bytes.saturating_add(1),
            ..self.source.clone()
        };
        plan(
            &reencoded,
            self.request.target_bytes,
            self.request.codec,
            self.request.all_tracks,
            self.request.audio.as_ref(),
            self.end - self.start,
        )
    }
}

fn lower_thread_priority() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: GetCurrentThread returns a pseudo handle valid for the calling thread.
    let lowered = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    if let Err(error) = lowered {
        tracing::warn!(%error, "priorité basse de la compression non appliquée");
    }
}

mod encode;

use encode::Encode;

#[cfg(test)]
mod losses_tests;
#[cfg(test)]
mod tests;

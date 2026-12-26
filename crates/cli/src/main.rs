#[cfg(windows)]
mod capture;
mod commands;
#[cfg(windows)]
mod compress;
#[cfg(windows)]
mod encoders;
mod parsing;
#[cfg(windows)]
mod play;
#[cfg(windows)]
mod probe;
#[cfg(windows)]
mod probe_audio;
#[cfg(windows)]
mod probe_av;
#[cfg(windows)]
mod probe_exclusion;
#[cfg(windows)]
mod probe_gpu;
#[cfg(windows)]
mod probe_loopback;
#[cfg(windows)]
mod probe_memory;
#[cfg(windows)]
mod probe_mf;
#[cfg(windows)]
mod replay;
#[cfg(windows)]
mod sources;

use anyhow::Result;
use clap::Parser;
use palaclips_engine::replay::{buffer_window, estimate_buffer_bytes};
use palaclips_engine::{EngineConfig, VERSION};
use tracing_subscriber::fmt::writer::BoxMakeWriter;

use crate::commands::{Cli, Command};

fn prints_json(command: &Command) -> bool {
    match command {
        #[cfg(windows)]
        Command::Play(_) | Command::ProbeLoopback { .. } => true,
        _ => false,
    }
}

#[expect(clippy::too_many_lines)]
fn main() -> Result<()> {
    let command = Cli::parse().command;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_writer(if prints_json(&command) {
            BoxMakeWriter::new(std::io::stderr)
        } else {
            BoxMakeWriter::new(std::io::stdout)
        })
        .init();

    match command {
        Command::Info => {
            println!("palaclips-engine {VERSION}");
            println!(
                "{}",
                serde_json::to_string_pretty(&EngineConfig::default())?
            );
        }
        Command::Estimate {
            video_kbps,
            audio_tracks,
            duration,
        } => {
            let window = buffer_window(
                duration,
                palaclips_engine::config::VideoSettings::default().keyframe_interval_secs,
            );
            let audio = palaclips_engine::config::AudioSettings::default();
            let total_kbps = video_kbps.saturating_add(audio.total_kbps(audio_tracks));
            let bytes = estimate_buffer_bytes(total_kbps, window);
            println!("≈ {:.0} Mo", bytes as f64 / 1_000_000.0);
            println!(
                "fichier : {} octets par minute",
                palaclips_engine::replay::estimate_file_bytes(total_kbps, 60.0)
            );
        }
        #[cfg(windows)]
        Command::RecentClips { clips_dir, limit } => {
            let root = match clips_dir {
                Some(dir) => dir,
                None => palaclips_engine::paths::default_clips_dir()?,
            };
            let clips = palaclips_engine::library::recent_clips(&root, limit)?;
            let space = palaclips_engine::library::disk_space(&root)?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &serde_json::json!({ "clips": clips, "disk": space })
                )?
            );
        }
        #[cfg(windows)]
        Command::Recycle { file } => palaclips_engine::library::recycle_or_refuse(&file)?,
        #[cfg(windows)]
        Command::GameName { exe_name } => {
            let resolved = palaclips_engine::games::resolve(&exe_name);
            println!(
                "{} ({})",
                resolved.name,
                if resolved.from_metadata_lookup {
                    "processus trouvé, nom figé à la première sauvegarde"
                } else {
                    "processus absent, nom d'exe nettoyé, non figé"
                }
            );
        }
        #[cfg(windows)]
        Command::FfmpegInfo => encoders::ffmpeg_info()?,
        #[cfg(windows)]
        Command::ProbeMf { probe } => probe_mf::probe_mf(&probe)?,
        #[cfg(windows)]
        Command::ProbeEncoderThreads {
            encoder,
            width,
            height,
            fps,
            frames,
        } => encoders::probe_encoder_threads(&encoder, width, height, fps, frames)?,
        #[cfg(windows)]
        Command::Calibrate { settings } => sources::calibrate(settings.as_deref())?,
        #[cfg(windows)]
        Command::AudioSources => sources::audio_sources()?,
        #[cfg(windows)]
        Command::Preview {
            target,
            seconds,
            out,
        } => sources::preview(&target, seconds, &out)?,
        #[cfg(windows)]
        Command::TryOutput {
            codec,
            encoder,
            width,
            height,
            fps,
            skip_limit,
        } => encoders::try_output(codec, encoder, width, height, fps, skip_limit)?,
        #[cfg(windows)]
        Command::ListTargets { json } => sources::list_targets(json)?,
        #[cfg(windows)]
        Command::CaptureVideo { capture } => capture::run_capture(&capture, Vec::new())?,
        #[cfg(windows)]
        Command::Replay { replay } => replay::run_replay(&replay)?,
        #[cfg(windows)]
        Command::Compress { compress } => compress::run(&compress)?,
        #[cfg(windows)]
        Command::ProbeMemory { probe } => probe_memory::probe_memory(&probe)?,
        #[cfg(windows)]
        Command::ProbeGpuPriority {
            seconds,
            rounds,
            load_ms,
            window,
        } => probe_gpu::probe_gpu_priority(seconds, rounds, load_ms, window)?,
        #[cfg(windows)]
        Command::GpuLoad {
            seconds,
            draw_ms,
            window,
        } => probe_gpu::gpu_load(seconds, draw_ms, window)?,
        #[cfg(windows)]
        Command::CaptureAv(args) => capture::capture_av(args)?,
        #[cfg(windows)]
        Command::CaptureApps(args) => capture::capture_apps(args)?,
        #[cfg(windows)]
        Command::ProbeWgc {
            target,
            seconds,
            min_interval_ms,
        } => probe::probe_wgc(&target, seconds, min_interval_ms)?,
        #[cfg(windows)]
        Command::ProbeHdr { target } => probe::probe_hdr(&target)?,
        #[cfg(windows)]
        Command::ProbeFullscreen { seconds } => probe::probe_fullscreen(seconds)?,
        #[cfg(windows)]
        Command::Diagnostic { out } => {
            let (settings, logs) = (
                palaclips_engine::paths::settings_path()?,
                palaclips_engine::paths::log_dir()?,
            );
            let entries = palaclips_engine::diagnostic::entries(&settings, &logs);
            palaclips_engine::diagnostic::write_archive(&out, &entries)?;
            for entry in &entries {
                println!("{} ({} octets)", entry.name, entry.contents.len());
            }
        }
        #[cfg(windows)]
        Command::ProbeAudio {
            mic,
            app,
            device,
            seconds,
        } => probe_audio::probe_audio(mic, app.as_deref(), device.as_deref(), seconds)?,
        #[cfg(windows)]
        Command::ProbeAvEmitter { seconds, device } => {
            probe_av::probe_av_emitter(seconds, device.as_deref())?
        }
        #[cfg(windows)]
        Command::ResolveTarget { target } => sources::resolve_target(&target)?,
        #[cfg(windows)]
        Command::ListAudioSessions { json } => sources::list_audio_sessions(json)?,
        Command::MigrateData {
            old_roaming,
            old_local,
            new_roaming,
            new_local,
        } => {
            let migration = palaclips_engine::migrate::migrate_data(
                &palaclips_engine::migrate::DataDirs {
                    roaming: old_roaming,
                    local: old_local,
                },
                &palaclips_engine::migrate::DataDirs {
                    roaming: new_roaming,
                    local: new_local,
                },
            )?;
            println!(
                "{} élément(s) déplacé(s), {} gardé(s) à l'ancien emplacement",
                migration.moved.len(),
                migration.kept.len()
            );
        }
        #[cfg(windows)]
        Command::ProbeLoopback {
            seconds,
            buffer_ms,
            amplitude,
        } => probe_loopback::probe_loopback(seconds, buffer_ms, amplitude)?,
        #[cfg(windows)]
        Command::ProbeExclusion {
            seconds,
            device,
            chimes_at,
            include_pid,
            out,
        } => probe_exclusion::probe_exclusion(
            seconds,
            device.as_deref(),
            &chimes_at,
            include_pid,
            &out,
        )?,
        #[cfg(windows)]
        Command::PlayChime { count, stopped } => {
            use palaclips_engine::chime::Sound;
            println!("PID {}", std::process::id());
            for _ in 0..count {
                palaclips_engine::chime::play(if stopped {
                    Sound::RecordingStopped
                } else {
                    Sound::Saved
                });
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
        #[cfg(windows)]
        Command::PlayTone {
            hz,
            amplitude,
            window,
            seconds,
            device,
        } => probe_av::play_tone(hz, amplitude, seconds, device.as_deref(), window)?,
        #[cfg(windows)]
        Command::Play(args) => play::play(&args)?,
    }
    Ok(())
}

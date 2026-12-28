use std::path::Path;

use anyhow::Result;
use palaclips_engine::EngineConfig;
use palaclips_engine::config::CaptureTarget;

pub fn list_targets(json: bool) -> Result<()> {
    use palaclips_engine::capture::{TargetInfo, list_targets};

    let targets = list_targets()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&targets)?);
        return Ok(());
    }
    for target in &targets {
        match target {
            TargetInfo::Monitor {
                device_name,
                monitor_path: _,
                name,
                width,
                height,
                refresh_rate,
                primary,
            } => {
                let primary = if *primary { " (principal)" } else { "" };
                println!(
                    "monitor:{device_name:<14} {width}x{height} @ {refresh_rate} Hz  {name}{primary}"
                );
            }
            TargetInfo::Window {
                exe_name,
                title,
                width,
                height,
                minimized,
                ..
            } => {
                let minimized = if *minimized { " (réduite)" } else { "" };
                println!("window:{exe_name:<30} {width}x{height}  {title}{minimized}")
            }
        }
    }
    Ok(())
}

pub fn resolve_target(target: &CaptureTarget) -> Result<()> {
    use palaclips_engine::capture::{ResolvedTarget, resolve_target};

    match resolve_target(target)? {
        ResolvedTarget::Monitor(monitor) => {
            println!("écran {}", monitor.device_name()?);
        }
        ResolvedTarget::Window(window) => {
            let monitor = window
                .monitor()
                .and_then(|monitor| monitor.device_name().ok())
                .unwrap_or_default();
            println!("fenêtre « {} » sur {monitor}", window.title()?);
        }
    }
    Ok(())
}

pub fn preview(target: &CaptureTarget, seconds: u64, out: &Path) -> Result<()> {
    use palaclips_engine::capture::{
        PreviewCapture, PreviewEvent, TargetInfo, app_icon, list_targets,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    std::fs::create_dir_all(out)?;
    if let CaptureTarget::Window { exe_name, .. } = target {
        let process_id = list_targets()?.into_iter().find_map(|info| match info {
            TargetInfo::Window {
                exe_name: name,
                process_id,
                ..
            } if name.eq_ignore_ascii_case(exe_name) => Some(process_id),
            _ => None,
        });
        match process_id.and_then(app_icon) {
            Some(png) => {
                std::fs::write(out.join("icon.png"), &png)?;
                println!("icône : {} octets", png.len());
            }
            None => println!("icône : aucune"),
        }
    }
    let count = std::sync::Arc::new(AtomicUsize::new(0));
    let written = count.clone();
    let dir = out.to_path_buf();
    let started = std::time::Instant::now();
    let capture = PreviewCapture::start(
        target,
        Box::new(move |told| {
            let PreviewEvent::Picture(jpeg) = told else {
                println!("{:>5} ms  {told:?}", started.elapsed().as_millis());
                return;
            };
            let index = written.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("preview-{index}.jpg"));
            println!(
                "{:>5} ms  {} octets  {}",
                started.elapsed().as_millis(),
                jpeg.len(),
                path.display()
            );
            if let Err(error) = std::fs::write(&path, jpeg) {
                eprintln!("écriture impossible : {error}");
            }
        }),
    )?;
    std::thread::sleep(std::time::Duration::from_secs(seconds));
    drop(capture);
    println!("{} aperçus en {seconds} s", count.load(Ordering::Relaxed));
    Ok(())
}

pub fn audio_sources() -> Result<()> {
    use palaclips_engine::sources::{app_sessions, audio_devices};

    for (input, title) in [(false, "Sorties"), (true, "Entrées")] {
        println!("{title} :");
        for device in audio_devices(input)? {
            let default = if device.default { " (défaut)" } else { "" };
            println!("  {}{default}", device.name);
        }
    }
    println!("Applis avec une session audio :");
    for session in app_sessions()? {
        println!(
            "  {:<28} {:<34} PID {:>6}  crête {:.3}",
            session.app_name, session.exe_name, session.process_id, session.peak
        );
    }
    Ok(())
}

pub fn list_audio_sessions(json: bool) -> Result<()> {
    use palaclips_engine::sources;
    wasapi::initialize_mta()
        .ok()
        .map_err(|error| anyhow::anyhow!("COM : {error}"))?;
    let processes = sources::processes()?;
    let sessions = sources::audio_sessions(&processes)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&sessions)?);
        return Ok(());
    }
    for session in &sessions {
        let exe = session.exe_name.as_deref().unwrap_or("?");
        let root = sources::root_pid(&processes, exe).unwrap_or(session.pid);
        println!(
            "{:<28} PID {:>6} (racine {:>6})  {:<8} crête {:.3}  {}  {}",
            exe,
            session.pid,
            root,
            if session.active { "active" } else { "inactive" },
            session.peak,
            session.device,
            session.display_name
        );
    }
    if let Some(window) = palaclips_engine::foreground::foreground_window() {
        println!(
            "premier plan : {} (PID {}, couvre son écran : {}, barre de titre : {}, surcouche : {}, jeu Steam : {}, jeu : {})",
            window.exe_name,
            window.pid,
            window.covers_monitor,
            window.has_caption,
            window.overlay,
            window.steam_game,
            window.is_game()
        );
    }
    Ok(())
}

pub fn calibrate(settings: Option<&Path>) -> Result<()> {
    use palaclips_engine::engine::Engine;

    let config = match settings {
        Some(path) => {
            let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
            serde_json::from_value(json.get("engine").cloned().unwrap_or(json))?
        }
        None => EngineConfig::default(),
    };
    let engine = Engine::start(config)?;
    let started = std::time::Instant::now();
    let calibration = engine.handle().calibrate()?;
    println!("calibrage en {:.1} s", started.elapsed().as_secs_f64());
    for track in &calibration.tracks {
        match track.measurement {
            Some(measured) => println!(
                "  {:<14} {:+7.1} ms (paires {}, écart {:.1} ms)",
                track.title, measured.late_ms, measured.pairs, measured.spread_ms
            ),
            None => println!("  {:<14} non mesurée", track.title),
        }
    }
    println!(
        "propositions : mix {:?}, micro {:?}, jeu {:?}, applis {:?}",
        calibration.mix_ms, calibration.microphone_ms, calibration.game_ms, calibration.apps
    );
    Ok(())
}

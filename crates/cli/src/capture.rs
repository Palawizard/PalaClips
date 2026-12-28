use std::path::PathBuf;

use anyhow::Result;
use clap::Args;
use palaclips_engine::audio::AudioSource;
use palaclips_engine::config::{
    CaptureTarget, EncoderChoice, GpuPriority, OutputResolution, VideoCodec, VideoQuality,
    VideoSettings,
};
use wasapi::Direction;

use crate::parsing::{parse_codec, parse_encoder, parse_quality, parse_target};
use crate::probe_audio::find_device;

#[derive(Debug, Args)]
pub struct CaptureArgs {
    #[command(flatten)]
    pub video: VideoArgs,
    #[arg(long, default_value_t = 10)]
    pub seconds: u64,
    #[arg(long)]
    pub out: PathBuf,
    #[arg(
        long,
        help = "2e encodage de la même capture, vidéo seule, dans ce fichier"
    )]
    pub also_out: Option<PathBuf>,
    #[arg(long, help = "Hauteur du 2e encodage ; absente = native")]
    pub also_height: Option<u32>,
    #[arg(
        long,
        help = "Images par seconde du 2e encodage ; absent = comme le 1er"
    )]
    pub also_fps: Option<u32>,
    #[arg(long, help = "Débit du 2e encodage en Mb/s ; absent = préréglage")]
    pub also_bitrate_mbps: Option<u32>,
    #[arg(long, value_parser = parse_codec, help = "Codec du 2e encodage ; absent = comme le 1er")]
    pub also_codec: Option<VideoCodec>,
    #[arg(long, value_parser = parse_encoder, help = "Encodeur du 2e encodage : auto, materiel ou cpu")]
    pub also_encoder: Option<EncoderChoice>,
}

impl CaptureArgs {
    fn also_settings(&self) -> VideoSettings {
        let first = self.video.video_settings();
        VideoSettings {
            fps: self.also_fps.unwrap_or(first.fps),
            resolution: self.also_height.map_or(OutputResolution::Native, |height| {
                OutputResolution::Height { height }
            }),
            codec: self.also_codec.unwrap_or(first.codec),
            encoder: self.also_encoder.unwrap_or(first.encoder),
            quality: if self.also_bitrate_mbps.is_some() {
                VideoQuality::Custom
            } else {
                first.quality
            },
            bitrate_kbps: self
                .also_bitrate_mbps
                .map_or(first.bitrate_kbps, |mbps| mbps * 1_000),
            ..first
        }
    }
}

#[derive(Debug, Args)]
pub struct VideoArgs {
    #[arg(long, value_parser = parse_target, default_value = "primary")]
    pub target: CaptureTarget,
    #[arg(long, default_value_t = 60)]
    pub fps: u32,
    #[arg(long, value_parser = parse_codec, default_value = "h264")]
    pub codec: VideoCodec,
    #[arg(long, value_parser = parse_encoder, default_value = "auto", help = "auto, materiel ou cpu")]
    pub encoder: EncoderChoice,
    #[arg(
        long,
        help = "Hauteur de sortie (mise à l'échelle GPU) ; absente = native"
    )]
    pub height: Option<u32>,
    #[arg(long, value_parser = parse_quality, default_value = "equilibre")]
    pub quality: VideoQuality,
    #[arg(long, help = "Débit libre en Mb/s (remplace le préréglage)")]
    pub bitrate_mbps: Option<u32>,
    #[arg(long)]
    pub no_cursor: bool,
    #[arg(long)]
    pub border: bool,
    #[arg(
        long,
        help = "Priorité GPU temps réel : capture fluide même GPU à 100 %, au prix de fps du jeu"
    )]
    pub capture_priority: bool,
}

impl VideoArgs {
    pub fn video_settings(&self) -> VideoSettings {
        VideoSettings {
            fps: self.fps,
            resolution: self.height.map_or(OutputResolution::Native, |height| {
                OutputResolution::Height { height }
            }),
            codec: self.codec,
            encoder: self.encoder,
            quality: if self.bitrate_mbps.is_some() {
                VideoQuality::Custom
            } else {
                self.quality
            },
            bitrate_kbps: self
                .bitrate_mbps
                .map_or(VideoSettings::default().bitrate_kbps, |mbps| mbps * 1_000),
            capture_cursor: !self.no_cursor,
            draw_border: self.border,
            gpu_priority: if self.capture_priority {
                GpuPriority::Capture
            } else {
                GpuPriority::Game
            },
            ..VideoSettings::default()
        }
    }
}

#[derive(Debug, Args)]
pub struct AvArgs {
    #[command(flatten)]
    pub capture: CaptureArgs,
    #[arg(long, help = "Sans la piste mix complet")]
    pub no_mix: bool,
    #[arg(long, help = "Sans la piste micro")]
    pub no_mic: bool,
    #[arg(
        long,
        help = "Sortie à enregistrer en loopback (partie du nom) ; absente = sortie par défaut"
    )]
    pub mix_device: Option<String>,
    #[arg(long, help = "Micro (partie du nom) ; absent = micro par défaut")]
    pub mic_device: Option<String>,
    #[arg(
        long,
        default_value_t = 0.0,
        allow_hyphen_values = true,
        help = "Gain du micro en dB (-20 à +20)"
    )]
    pub mic_gain_db: f32,
    #[arg(
        long,
        default_value_t = 0,
        allow_hyphen_values = true,
        help = "Décalage de synchro de la piste mix en ms (positif = son retardé)"
    )]
    pub mix_offset_ms: i32,
    #[arg(
        long,
        default_value_t = 0,
        allow_hyphen_values = true,
        help = "Décalage de synchro de la piste micro en ms (positif = son retardé)"
    )]
    pub mic_offset_ms: i32,
}

#[derive(Debug, Args)]
pub struct AppsArgs {
    #[command(flatten)]
    pub capture: CaptureArgs,
    #[arg(
        long = "app",
        help = "Nom d'exe d'une appli (répétable), capturée avec ses processus enfants"
    )]
    pub apps: Vec<String>,
    #[arg(
        long,
        help = "Ajoute la piste « Jeu » (dernière appli en plein écran ou sans bordure, ou l'appli de la fenêtre capturée)"
    )]
    pub game: bool,
    #[arg(long, help = "Fixe la piste « Jeu » sur ce nom d'exe")]
    pub game_exe: Option<String>,
    #[arg(long, help = "Sans la piste mix complet")]
    pub no_mix: bool,
    #[arg(
        long,
        help = "Sortie à enregistrer en loopback pour la piste mix (partie du nom) ; absente = sortie par défaut"
    )]
    pub mix_device: Option<String>,
    #[arg(long, help = "Ajoute la piste micro (micro par défaut)")]
    pub mic: bool,
}

pub fn capture_av(args: AvArgs) -> Result<()> {
    let AvArgs {
        capture,
        no_mix,
        no_mic,
        mix_device,
        mic_device,
        mic_gain_db,
        mix_offset_ms,
        mic_offset_ms,
    } = args;
    let device_id = |direction, name: Option<String>| -> Result<Option<String>> {
        name.map(|name| Ok(find_device(direction, &name)?.get_id()?))
            .transpose()
    };
    let mut audio = Vec::new();
    if !no_mix {
        audio.push((
            AudioSource::SystemMix {
                device_id: device_id(Direction::Render, mix_device)?,
            },
            mix_offset_ms,
        ));
    }
    if !no_mic {
        audio.push((
            AudioSource::Microphone {
                device_id: device_id(Direction::Capture, mic_device)?,
                gain_db: mic_gain_db,
            },
            mic_offset_ms,
        ));
    }
    run_capture(&capture, audio)
}

pub fn capture_apps(args: AppsArgs) -> Result<()> {
    let AppsArgs {
        capture,
        apps,
        game,
        game_exe,
        no_mix,
        mix_device,
        mic,
    } = args;
    let mut audio = Vec::new();
    if !no_mix {
        let device_id = mix_device
            .map(|name| -> Result<String> { Ok(find_device(Direction::Render, &name)?.get_id()?) })
            .transpose()?;
        audio.push((AudioSource::SystemMix { device_id }, 0));
    }
    if mic {
        audio.push((
            AudioSource::Microphone {
                device_id: None,
                gain_db: 0.0,
            },
            0,
        ));
    }
    for exe_name in apps {
        audio.push((AudioSource::Application { exe_name }, 0));
    }
    if game || game_exe.is_some() {
        let current =
            palaclips_engine::foreground::CurrentGame::new(game_exe, &capture.video.target);
        audio.push((AudioSource::Game(current), 0));
    }
    run_capture(&capture, audio)
}

#[expect(clippy::too_many_lines)]
pub fn run_capture(args: &CaptureArgs, audio: Vec<(AudioSource, i32)>) -> Result<()> {
    use palaclips_engine::audio::{AudioTrack, Mixdown, SAMPLE_RATE, TrackSpec};
    use palaclips_engine::capture::{VideoCapture, WhenRefused};
    use palaclips_engine::clock::{HNS_PER_SECOND, Hns};
    use palaclips_engine::encode::{pick_encoder, video_encoders};
    use palaclips_engine::events::EngineEvent;
    use palaclips_engine::mux::{Mp4Writer, MuxStream};

    let video = args.video.video_settings();
    palaclips_engine::capture::set_gpu_priority(video.gpu_priority);
    let encoders = video_encoders()?;
    let encoder = pick_encoder(&encoders, video.codec, video.encoder)?;
    let capture = VideoCapture::start(
        &args.video.target,
        &video,
        &encoder.name,
        WhenRefused::TakeItsScreen,
    )?;
    if let Some(EngineEvent::Alert { message, .. }) = capture.alert() {
        println!("{message}");
    }
    let stream = capture.stream().clone();
    let also = match &args.also_out {
        Some(path) => {
            let settings = args.also_settings();
            let name = pick_encoder(&encoders, settings.codec, settings.encoder)?
                .name
                .clone();
            let output = capture.add_output(&settings, &name)?;
            let second = output.stream().clone();
            println!(
                "2e encodage : {name} → {}x{} @ {} i/s → {}",
                second.size.width,
                second.size.height,
                second.fps,
                path.display()
            );
            let mut writer = Mp4Writer::create(
                path,
                &[MuxStream {
                    codec_parameters: second.codec_parameters.clone(),
                    time_base: second.time_base,
                    frame_rate: Some(second.fps),
                    title: None,
                }],
            )?;
            let packets = output.packets().clone();
            let thread = std::thread::spawn(move || -> Result<Mp4Writer> {
                for packet in packets {
                    writer.write(0, packet)?;
                }
                Ok(writer)
            });
            Some((output, thread))
        }
        None => None,
    };
    let tracks = audio
        .into_iter()
        .enumerate()
        .map(|(index, (source, offset_ms))| {
            let spec = TrackSpec {
                title: source.label(),
                source,
                sync_offset: Hns::from_millis(offset_ms.into()),
                codec: palaclips_engine::config::AudioCodec::default(),
                kbps: palaclips_engine::config::DEFAULT_AUDIO_KBPS,
            };
            AudioTrack::start(index, spec, stream.origin, Mixdown::None)
        })
        .collect::<palaclips_engine::Result<Vec<_>>>()?;
    println!(
        "{} → {}x{} @ {} i/s, {} s, {} piste(s) audio",
        encoder.name,
        stream.size.width,
        stream.size.height,
        stream.fps,
        args.seconds,
        tracks.len()
    );

    let mut specs = vec![MuxStream {
        codec_parameters: stream.codec_parameters.clone(),
        time_base: stream.time_base,
        frame_rate: Some(stream.fps),
        title: None,
    }];
    let mut receivers = vec![capture.packets().clone()];
    for track in &tracks {
        specs.push(MuxStream {
            codec_parameters: track.stream().codec_parameters.clone(),
            time_base: track.stream().time_base,
            frame_rate: None,
            title: Some(track.stream().title.clone()),
        });
        receivers.push(track.packets().clone());
    }
    let mut writer = Mp4Writer::create(&args.out, &specs)?;
    let writer_thread = std::thread::spawn(move || -> Result<(Mp4Writer, Vec<Hns>)> {
        let mut last_arrival = vec![None::<Hns>; receivers.len()];
        let mut max_arrival_gap = vec![Hns(0); receivers.len()];
        let mut select = crossbeam_channel::Select::new();
        for receiver in &receivers {
            select.recv(receiver);
        }
        let mut open = receivers.len();
        while open > 0 {
            let operation = select.select();
            let index = operation.index();
            match operation.recv(&receivers[index]) {
                Ok(packet) => {
                    let now = Hns::now();
                    if let Some(last) = last_arrival[index] {
                        max_arrival_gap[index] = max_arrival_gap[index].max(now - last);
                    }
                    last_arrival[index] = Some(now);
                    writer.write(index, packet)?
                }
                Err(_) => {
                    select.remove(index);
                    open -= 1;
                }
            }
        }
        Ok((writer, max_arrival_gap))
    });

    let half_frame = Hns(HNS_PER_SECOND / stream.fps as i64 / 2);
    let end = stream.origin + Hns(args.seconds as i64 * HNS_PER_SECOND);
    let audio_lead = Hns::from_millis(100);
    let until_audio_stop = (end - audio_lead - Hns::now()).0.max(0) as u64;
    std::thread::sleep(std::time::Duration::from_nanos(until_audio_stop * 100));
    for track in &tracks {
        track.finish_at(end);
    }
    let remaining = (end - half_frame - Hns::now()).0.max(0) as u64;
    std::thread::sleep(std::time::Duration::from_nanos(remaining * 100));
    if let Some((output, thread)) = also {
        let stats = output.stop()?;
        thread
            .join()
            .map_err(|_| anyhow::anyhow!("le fil d'écriture du 2e encodage a paniqué"))??
            .finish()?;
        println!(
            "2e encodage : {} images ({} dupliquées, {} en retard, retard max {:.2} ms)",
            stats.frames,
            stats.duplicated,
            stats.late,
            stats.max_lateness.0 as f64 / 10_000.0
        );
    }
    let stats = capture.stop()?;
    let mut track_reports = Vec::new();
    for track in tracks {
        let title = track.stream().title.clone();
        let alerts = track.alerts().clone();
        let track_stats = track.stop(end)?;
        track_reports.push((title, track_stats, alerts.try_iter().collect::<Vec<_>>()));
    }
    let (writer, max_arrival_gap) = writer_thread
        .join()
        .map_err(|_| anyhow::anyhow!("le fil d'écriture a paniqué"))??;
    writer.finish()?;
    println!(
        "{} images écrites ({} reçues de Windows, {} dupliquées, {} changements de résolution, retard max {:.2} ms) → {}",
        stats.frames,
        stats.captured,
        stats.duplicated,
        stats.resolution_changes,
        stats.max_lateness.0 as f64 / 10_000.0,
        args.out.display()
    );
    let ms = |frames: u64| frames * 1_000 / u64::from(SAMPLE_RATE);
    for ((title, track, alerts), arrival_gap) in
        track_reports.into_iter().zip(&max_arrival_gap[1..])
    {
        println!(
            "piste « {title} » : {} paquets WASAPI, silence comblé {} ms, chevauchement coupé {} ms, {} corrections de dérive, {} changements de périphérique ou rattachements, crête {:.3}, écart max entre paquets AAC reçus {:.0} ms",
            track.packets,
            ms(track.fill.silence_frames),
            ms(track.fill.dropped_frames),
            track.fill.drift_corrections,
            track.device_switches,
            track.peak,
            arrival_gap.0 as f64 / 10_000.0
        );
        for alert in alerts {
            if let EngineEvent::Alert { message, .. } = alert {
                println!("  alerte : {message}");
            }
        }
    }
    Ok(())
}

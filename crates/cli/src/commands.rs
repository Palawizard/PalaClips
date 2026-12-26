use std::path::PathBuf;

use clap::{Parser, Subcommand};
use palaclips_engine::config::{CaptureTarget, EncoderChoice, VideoCodec};

use crate::parsing::{parse_codec, parse_encoder, parse_target};
#[cfg(windows)]
use crate::{capture, compress, play, probe_av, probe_memory, probe_mf, replay};

#[derive(Debug, Parser)]
#[command(
    name = "palaclips-cli",
    version,
    about = "Banc de test du moteur PalaClips"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    #[command(about = "Affiche la version et la configuration par défaut (JSON)")]
    Info,
    #[command(about = "Estime la RAM du buffer de replay")]
    Estimate {
        #[arg(long, default_value_t = 40_000)]
        video_kbps: u32,
        #[arg(long, default_value_t = 3)]
        audio_tracks: usize,
        #[arg(long, default_value_t = 60)]
        duration: u32,
    },
    #[cfg(windows)]
    #[command(
        about = "Derniers clips du dossier : durée, pistes lues dans le fichier, miniature (JSON)"
    )]
    RecentClips {
        #[arg(long, help = "Dossier des clips ; absent = Vidéos\\PalaClips")]
        clips_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 5)]
        limit: usize,
    },
    #[cfg(windows)]
    #[command(
        about = "Nom de jeu choisi pour un exe en cours d'exécution (métadonnées, puis nom d'exe nettoyé)"
    )]
    GameName {
        #[arg(help = "Nom d'exe, ex. FortniteClient-Win64-Shipping.exe")]
        exe_name: String,
    },
    #[cfg(windows)]
    #[command(
        about = "Met un fichier à la Corbeille, ou le laisse en place si Windows allait le supprimer définitivement"
    )]
    Recycle {
        #[arg(help = "Chemin complet du fichier")]
        file: PathBuf,
    },
    #[cfg(windows)]
    #[command(about = "Affiche la version de FFmpeg liée et les encodeurs vidéo matériels")]
    FfmpegInfo,
    #[cfg(windows)]
    #[command(
        about = "Pilote directement l'encodeur H.264 de Windows (MFT) et mesure sa mémoire selon ses réglages ICodecAPI"
    )]
    ProbeMf {
        #[command(flatten)]
        probe: probe_mf::ProbeMfArgs,
    },
    #[cfg(windows)]
    #[command(
        about = "Ouvre un encodeur vidéo, encode des images et liste les fils qu'il crée (module de départ, priorité)"
    )]
    ProbeEncoderThreads {
        #[arg(long, default_value = "h264_mf")]
        encoder: String,
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 60)]
        fps: u32,
        #[arg(long, default_value_t = 120)]
        frames: i64,
    },
    #[cfg(windows)]
    #[command(
        about = "Calibre la synchro par piste (flash + bip plein écran ~12 s) avec les réglages audio d'un settings.json, sans rien enregistrer"
    )]
    Calibrate {
        #[arg(long)]
        settings: Option<PathBuf>,
    },
    #[cfg(windows)]
    #[command(about = "Liste les périphériques audio et les applis qui ont une session audio")]
    AudioSources,
    #[cfg(windows)]
    #[command(about = "Capture des aperçus (JPEG ~1/s) et l'icône d'une cible dans un dossier")]
    Preview {
        #[arg(long, value_parser = parse_target, default_value = "primary")]
        target: CaptureTarget,
        #[arg(long, default_value_t = 3)]
        seconds: u64,
        #[arg(long)]
        out: PathBuf,
    },
    #[cfg(windows)]
    #[command(about = "Essaie d'ouvrir l'encodeur matériel à une taille et un fps donnés")]
    TryOutput {
        #[arg(long, value_parser = parse_codec, default_value = "h264")]
        codec: VideoCodec,
        #[arg(long, value_parser = parse_encoder, default_value = "auto")]
        encoder: EncoderChoice,
        #[arg(long)]
        width: u32,
        #[arg(long)]
        height: u32,
        #[arg(long, default_value_t = 60)]
        fps: u32,
        #[arg(long, help = "Ignore la limite connue du codec et essaie quand même")]
        skip_limit: bool,
    },
    #[cfg(windows)]
    #[command(about = "Liste les écrans et fenêtres capturables")]
    ListTargets {
        #[arg(long, help = "Sortie JSON")]
        json: bool,
    },
    #[cfg(windows)]
    #[command(
        about = "Compresse une vidéo sous une taille cible (débit, résolution et fps calculés, taille vérifiée, 3 essais au plus)"
    )]
    Compress {
        #[command(flatten)]
        compress: compress::CompressArgs,
    },
    #[cfg(windows)]
    #[command(
        about = "Replay armé : Entrée sauvegarde les dernières secondes (début sur image clé), q quitte ; affiche la RAM et la latence"
    )]
    Replay {
        #[command(flatten)]
        replay: replay::ReplayArgs,
    },
    #[cfg(windows)]
    #[command(
        about = "Mémoire du processus étape par étape : D3D11, sondage des encodeurs, capture + encodeur, pistes audio"
    )]
    ProbeMemory {
        #[command(flatten)]
        probe: probe_memory::ProbeMemoryArgs,
    },
    #[cfg(windows)]
    #[command(
        about = "Latence de la conversion d'image sous GPU saturé (processus de charge lancé puis arrêté), selon la priorité GPU demandée"
    )]
    ProbeGpuPriority {
        #[arg(long, default_value_t = 5, help = "Durée de chaque essai")]
        seconds: u64,
        #[arg(long, default_value_t = 2)]
        rounds: u32,
        #[arg(
            long,
            default_value_t = 20.0,
            help = "Durée d'un appel de dessin de la charge, en ms (comme une image de jeu)"
        )]
        load_ms: f64,
        #[arg(
            long,
            help = "La charge ouvre une fenêtre 640×360 au premier plan, comme un jeu"
        )]
        window: bool,
    },
    #[cfg(windows)]
    #[command(hide = true)]
    GpuLoad {
        #[arg(long)]
        seconds: u64,
        #[arg(long)]
        draw_ms: f64,
        #[arg(long)]
        window: bool,
    },
    #[cfg(windows)]
    #[command(about = "Capture la vidéo d'une cible et l'encode sur le GPU dans un MP4")]
    CaptureVideo {
        #[command(flatten)]
        capture: capture::CaptureArgs,
    },
    #[cfg(windows)]
    #[command(about = "Capture vidéo + audio (piste 1 = mix complet, piste 2 = micro) dans un MP4")]
    CaptureAv(capture::AvArgs),
    #[cfg(windows)]
    #[command(
        about = "Capture vidéo + une piste par appli (piste 1 = mix complet, puis micro en option, puis les applis)"
    )]
    CaptureApps(capture::AppsArgs),
    #[cfg(windows)]
    #[command(about = "Test WGC : Video Processor sur le périphérique, cadence et horodatages QPC")]
    ProbeWgc {
        #[arg(long, value_parser = parse_target, default_value = "primary")]
        target: CaptureTarget,
        #[arg(long, default_value_t = 3)]
        seconds: u64,
        #[arg(
            long,
            default_value_t = 0,
            help = "MinUpdateInterval en ms (0 = défaut Windows)"
        )]
        min_interval_ms: u64,
    },
    #[cfg(windows)]
    #[command(
        about = "Écrit le zip de diagnostic (journaux, réglages anonymisés, infos système) et liste son contenu"
    )]
    Diagnostic {
        #[arg(long)]
        out: PathBuf,
    },
    #[cfg(windows)]
    #[command(
        about = "Chaque seconde : plein écran exclusif (D3DKMTCheckExclusiveOwnership), état des notifications et appli au premier plan"
    )]
    ProbeFullscreen {
        #[arg(long, default_value_t = 30)]
        seconds: u64,
    },
    #[cfg(windows)]
    #[command(
        about = "Test HDR : état HDR et blanc SDR des écrans, valeurs d'une image BGRA8 et FP16"
    )]
    ProbeHdr {
        #[arg(long, value_parser = parse_target, default_value = "primary")]
        target: CaptureTarget,
    },
    #[cfg(windows)]
    #[command(
        about = "Observe le flux WASAPI (loopback de la sortie par défaut ou micro) : horodatages QPC, drapeaux, trous, périphériques"
    )]
    ProbeAudio {
        #[arg(long, help = "Micro par défaut au lieu du loopback de la sortie")]
        mic: bool,
        #[arg(
            long,
            help = "Process loopback de cette appli (nom d'exe, arbre de processus) au lieu du loopback de la sortie"
        )]
        app: Option<String>,
        #[arg(
            long,
            help = "Loopback de cette sortie (partie du nom) au lieu de la sortie par défaut"
        )]
        device: Option<String>,
        #[arg(long, default_value_t = 10)]
        seconds: u64,
    },
    #[cfg(windows)]
    #[command(
        about = "Émetteur de test A/V : fenêtre plein écran qui flashe en même temps qu'un bip WASAPI, chaque seconde, sans compensation de latence (comme un jeu)"
    )]
    ProbeAvEmitter {
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        #[arg(
            long,
            help = "Sortie à utiliser (partie du nom) ; absente = sortie par défaut"
        )]
        device: Option<String>,
    },
    #[cfg(windows)]
    #[command(
        about = "Liste les sessions audio de toutes les sorties : appli, PID racine, crête instantanée"
    )]
    ListAudioSessions {
        #[arg(long, help = "Sortie JSON")]
        json: bool,
    },
    #[command(
        about = "Déplace les données d'anciens dossiers vers les nouveaux (migration du premier lancement)"
    )]
    MigrateData {
        #[arg(long)]
        old_roaming: PathBuf,
        #[arg(long)]
        old_local: PathBuf,
        #[arg(long)]
        new_roaming: PathBuf,
        #[arg(long)]
        new_local: PathBuf,
    },
    #[cfg(windows)]
    #[command(
        about = "Compare l'heure d'un signal dans le loopback avec celle où l'horloge de la sortie le joue"
    )]
    ProbeLoopback {
        #[arg(long, default_value_t = 12)]
        seconds: u32,
        #[arg(
            long,
            default_value_t = 40,
            help = "Tampon de rendu demandé, en millisecondes"
        )]
        buffer_ms: i64,
        #[arg(
            long,
            default_value_t = 0.0005,
            help = "Amplitude du signal (0 à 1), inaudible par défaut"
        )]
        amplitude: f32,
    },
    #[cfg(windows)]
    #[command(
        about = "Capture en même temps le loopback d'une sortie et « tout sauf ce processus » (process loopback exclusif) pendant que ce processus joue le son de PalaClips"
    )]
    ProbeExclusion {
        #[arg(long, default_value_t = 12)]
        seconds: u64,
        #[arg(
            long,
            help = "Sortie du loopback classique (partie du nom) ; absente = sortie par défaut"
        )]
        device: Option<String>,
        #[arg(
            long = "chime-at",
            help = "Instant du son joué par ce processus, en secondes (répétable)"
        )]
        chimes_at: Vec<f64>,
        #[arg(
            long,
            help = "Capture aussi ce seul processus (process loopback inclusif)"
        )]
        include_pid: Option<u32>,
        #[arg(long, help = "Dossier des captures (f32 mono 48 kHz)")]
        out: PathBuf,
    },
    #[cfg(windows)]
    #[command(about = "Joue un son de PalaClips depuis un autre processus")]
    PlayChime {
        #[arg(long, default_value_t = 1, help = "Nombre de sons, un par seconde")]
        count: u32,
        #[arg(
            long,
            help = "Son de fin d'enregistrement au lieu du son de sauvegarde"
        )]
        stopped: bool,
    },
    #[cfg(windows)]
    #[command(about = "Joue une sinusoïde sur une sortie (source de test), avec ou sans fenêtre")]
    PlayTone {
        #[arg(long, default_value_t = 440.0)]
        hz: f64,
        #[arg(
            long,
            default_value_t = 0.25,
            help = "Amplitude (0 = silence numérique)"
        )]
        amplitude: f64,
        #[arg(
            long,
            value_enum,
            help = "Ouvre une fenêtre noire : sans bordure plein écran (écran principal), surcouche plein écran absente de la barre des tâches, ou normale"
        )]
        window: Option<probe_av::ToneWindow>,
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        #[arg(
            long,
            help = "Sortie à utiliser (partie du nom) ; absente = sortie par défaut"
        )]
        device: Option<String>,
    },
    #[cfg(windows)]
    #[command(
        about = "Lit une vidéo avec le lecteur natif et mesure ouverture, déplacements et mémoire (JSON)"
    )]
    Play(play::PlayArgs),
    #[cfg(windows)]
    #[command(about = "Montre ce qu'une cible désigne (écran ou fenêtre retrouvée par nom d'exe)")]
    ResolveTarget {
        #[arg(long, value_parser = parse_target)]
        target: CaptureTarget,
    },
}

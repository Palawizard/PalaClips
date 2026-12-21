use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use crossbeam_channel::{Receiver, RecvTimeoutError, unbounded};
use palaclips_engine::paths::private_working_set;
use palaclips_engine::player::{Event, Player};
use serde_json::{Value, json};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetClientRect, IsWindow, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW,
    WS_POPUP,
};

use crate::probe_av::{create_window, pump_messages};
use crate::probe_mf::private_mb;

const TICK: Duration = Duration::from_millis(10);
const MEMORY_PERIOD: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(30);
const LONGEST_STOP: Duration = Duration::from_secs(3);
const MOST_LOST_SECS: f64 = 1.0;
const SEEK_STRIDE: f64 = 0.618_034;

#[derive(Debug, clap::Args)]
pub struct PlayArgs {
    #[arg(help = "Vidéo à lire")]
    file: PathBuf,
    #[arg(long, default_value_t = 0.0, help = "Position de départ en secondes")]
    start: f64,
    #[arg(long, help = "Arrête la lecture après ce nombre de secondes")]
    seconds: Option<f64>,
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "1",
        help = "Gain de chaque piste, dans l'ordre (0 = coupée)"
    )]
    gains: Vec<f32>,
    #[arg(
        long,
        default_value_t = 0,
        help = "Mesure ce nombre de déplacements répartis dans la vidéo avant de lire"
    )]
    seeks: u32,
    #[arg(long, default_value_t = 1280)]
    width: i32,
    #[arg(long, default_value_t = 720)]
    height: i32,
    #[arg(
        long,
        help = "Couvre l'écran principal, au premier plan mais sans prendre le clavier"
    )]
    fullscreen: bool,
}

#[derive(Clone, Copy)]
struct Memory {
    private_mb: f64,
    working_set_mb: f64,
}

impl Memory {
    fn now() -> Result<Self> {
        let working_set = private_working_set().context("jeu de travail privé illisible")?;
        Ok(Self {
            private_mb: private_mb()?,
            working_set_mb: working_set as f64 / 1e6,
        })
    }
}

struct Session {
    window: HWND,
    size: RECT,
    player: Player,
    events: Receiver<Event>,
    opened_at: Instant,
    memory: Vec<Memory>,
    audible: bool,
    sound_losses: u32,
    late_tracks: Vec<usize>,
}

impl Session {
    fn next_event(&mut self, at_most: Duration) -> Result<Option<Event>> {
        pump_messages();
        let mut size = RECT::default();
        // SAFETY: the window was created on this thread and the out-pointer is valid.
        let open = unsafe {
            IsWindow(Some(self.window)).as_bool() && GetClientRect(self.window, &mut size).is_ok()
        };
        if !open {
            bail!("fenêtre fermée");
        }
        if size != self.size {
            self.size = size;
            self.player.redraw();
        }
        if self.opened_at.elapsed() >= MEMORY_PERIOD * self.memory.len() as u32 {
            self.memory.push(Memory::now()?);
        }
        match self.events.recv_timeout(at_most.min(TICK)) {
            Ok(Event::Failed(error)) => Err(error.into()),
            Ok(event) => {
                match event {
                    Event::Audible(audible) => {
                        self.audible = audible;
                        self.sound_losses += u32::from(!audible);
                    }
                    Event::TrackTooLate { track } => self.late_tracks.push(track + 1),
                    _ => {}
                }
                Ok(Some(event))
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => bail!("lecteur arrêté"),
        }
    }

    fn expect<T>(&mut self, pick: impl Fn(Event) -> Option<T>) -> Result<(T, f64)> {
        let asked = Instant::now();
        while asked.elapsed() < PATIENCE {
            if let Some(found) = self.next_event(TICK)?.and_then(&pick) {
                return Ok((found, asked.elapsed().as_secs_f64() * 1_000.0));
            }
        }
        Err(anyhow!("le lecteur ne répond pas"))
    }

    fn shown(&mut self) -> Result<(f64, f64)> {
        self.expect(|event| match event {
            Event::Shown { at_secs } => Some(at_secs),
            _ => None,
        })
    }

    fn landed(&mut self) -> Result<(Option<f64>, f64)> {
        self.expect(|event| match event {
            Event::Shown { at_secs } => Some(Some(at_secs)),
            Event::Unreadable { .. } => Some(None),
            _ => None,
        })
    }

    fn measure_seeks(&mut self, count: u32, duration: f64) -> Result<Value> {
        ensure!(duration > 0.0, "durée du clip inconnue");
        let mut times = Vec::new();
        let mut worst_gap: Option<f64> = None;
        let mut unreadable = 0;
        for index in 1..=count {
            let target = (f64::from(index) * SEEK_STRIDE).fract() * duration;
            self.player.seek(target);
            let (at, took) = self.landed()?;
            match at {
                Some(at) => {
                    let gap = (target - at).abs();
                    worst_gap = Some(worst_gap.map_or(gap, |worst| worst.max(gap)));
                }
                None => unreadable += 1,
            }
            times.push(took);
        }
        times.sort_by(f64::total_cmp);
        let rank = |share: f64| times[((times.len() - 1) as f64 * share).round() as usize];
        Ok(json!({
            "count": times.len(),
            "median_ms": rounded(rank(0.5)),
            "p95_ms": rounded(rank(0.95)),
            "max_ms": rounded(rank(1.0)),
            "worst_gap_ms": worst_gap.map(|gap| rounded(gap * 1_000.0)),
            "unreadable": unreadable,
        }))
    }

    fn play(&mut self, seconds: Option<f64>) -> Result<Value> {
        self.player.play();
        let from = self.player.position_secs();
        let started = Instant::now();
        let mut ended = None;
        let mut moved = (from, started);
        while ended.is_none() && seconds.is_none_or(|most| started.elapsed().as_secs_f64() < most) {
            if let Some(Event::Ended { incomplete }) = self.next_event(TICK)? {
                ended = Some(incomplete);
            }
            let position = self.player.position_secs();
            if position != moved.0 {
                moved = (position, Instant::now());
            }
            ensure!(moved.1.elapsed() < LONGEST_STOP, "la lecture n'avance plus");
        }
        let played = self.player.position_secs() - from;
        let elapsed = started.elapsed().as_secs_f64();
        self.player.pause();
        check_pace(played, elapsed)?;
        Ok(json!({
            "ended": ended.is_some(),
            "file_incomplete": ended.unwrap_or(false),
            "played_s": rounded(played),
            "elapsed_s": rounded(elapsed),
        }))
    }
}

pub fn play(args: &PlayArgs) -> Result<()> {
    // SAFETY: plain process-wide setting, done before any window exists.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };
    let window = if args.fullscreen {
        create_window(WS_EX_NOACTIVATE | WS_EX_TOPMOST, WS_POPUP, None)?
    } else {
        create_window(
            WS_EX_NOACTIVATE,
            WS_OVERLAPPEDWINDOW,
            Some((80, 80, args.width, args.height)),
        )?
    };
    let report = report(args, window);
    // SAFETY: the window was created on this thread; the player that drew in it is gone.
    let closed = unsafe {
        if IsWindow(Some(window)).as_bool() {
            DestroyWindow(window)
        } else {
            Ok(())
        }
    };
    println!("{}", serde_json::to_string_pretty(&report?)?);
    Ok(closed?)
}

fn report(args: &PlayArgs, window: HWND) -> Result<Value> {
    let before = Memory::now()?;
    let (sender, events) = unbounded();
    let opened_at = Instant::now();
    let player = Player::open(&args.file, window, &args.gains, args.start, move |event| {
        let _ = sender.send(event);
    })?;
    let mut session = Session {
        window,
        size: RECT::default(),
        player,
        events,
        opened_at,
        memory: Vec::new(),
        audible: true,
        sound_losses: 0,
        late_tracks: Vec::new(),
    };
    let ((duration, tracks), opened_ms) = session.expect(|event| match event {
        Event::Opened {
            duration_secs,
            readable_tracks,
        } => Some((duration_secs, readable_tracks)),
        _ => None,
    })?;
    let (_, image_ms) = session.shown()?;
    let seeks = (args.seeks > 0)
        .then(|| session.measure_seeks(args.seeks, duration))
        .transpose()?;
    if seeks.is_some() {
        session.player.seek(args.start);
        session.landed()?;
    }
    let playback = session.play(args.seconds)?;
    let memory = |pick: fn(&Memory) -> f64| memory_report(&before, &session.memory, pick);
    let stats = session.player.stats();
    Ok(json!({
        "duration_s": rounded(duration),
        "readable_tracks": tracks,
        "late_tracks": session.late_tracks,
        "unreadable_sounds": stats.unreadable_sounds,
        "file_waits": stats.file_waits,
        "opened_ms": rounded(opened_ms),
        "first_image_ms": rounded(opened_ms + image_ms),
        "images": {
            "shown": stats.shown,
            "skipped": stats.skipped,
            "unreadable": stats.unreadable,
            "on_graphics_card": stats.on_graphics_card,
        },
        "audible": session.audible,
        "sound_losses": session.sound_losses,
        "outputs_opened": stats.outputs_opened,
        "seeks": seeks,
        "playback": playback,
        "private_mb": memory(|memory| memory.private_mb),
        "private_working_set_mb": memory(|memory| memory.working_set_mb),
    }))
}

fn memory_report(before: &Memory, during: &[Memory], pick: fn(&Memory) -> f64) -> Value {
    let (first, second) = during.split_at(during.len() / 2);
    let highest = |part: &[Memory]| part.iter().map(pick).max_by(f64::total_cmp).map(rounded);
    json!({
        "before": rounded(pick(before)),
        "highest_first_half": highest(first),
        "highest_second_half": highest(second),
        "last": during.last().map(pick).map(rounded),
    })
}

fn check_pace(played: f64, elapsed: f64) -> Result<()> {
    ensure!(
        elapsed - played < MOST_LOST_SECS,
        "{played:.2} s lues en {elapsed:.2} s"
    );
    Ok(())
}

fn rounded(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playback_that_loses_time_is_refused() {
        assert!(check_pace(19.7, 20.0).is_ok());
        assert!(check_pace(0.0, 2.0).is_err());
        assert!(check_pace(18.5, 20.0).is_err());
    }
}

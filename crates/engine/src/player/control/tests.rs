use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, unbounded};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use super::*;
use crate::encode::{Size, render_texture, warp_device};
use crate::library::{Container, Source, write_source};
use crate::player::output::{Heard, Silence};
use crate::player::painter::tests::pixel;
use crate::player::screen::Screen;
use crate::player::voices::{CHANNELS, RATE};

mod damaged;

const PATIENCE: Duration = Duration::from_secs(20);

struct Offscreen {
    device: ID3D11Device,
    centre: Arc<AtomicU8>,
    target: ID3D11Texture2D,
    lasts: usize,
    takes: Duration,
}

impl Screen for Offscreen {
    fn target(&mut self) -> Result<ID3D11Texture2D> {
        Ok(self.target.clone())
    }

    fn present(&mut self) -> Result<()> {
        std::thread::sleep(self.takes);
        let [_, green, ..] = pixel(&self.device, &self.target, 32, 18);
        self.centre.store(green, Ordering::Relaxed);
        self.lasts = self
            .lasts
            .checked_sub(1)
            .ok_or_else(|| EngineError::Encoder("écran perdu".into()))?;
        Ok(())
    }
}

#[derive(Default)]
struct Unplugged {
    output: Silence,
    writes: usize,
}

impl Output for Unplugged {
    fn wait(&mut self) {
        self.output.wait();
    }

    fn available(&mut self) -> Result<usize> {
        self.output.available()
    }

    fn write(&mut self, samples: &[f32]) -> Result<()> {
        self.writes += 1;
        if self.writes > 5 {
            return Err(EngineError::Audio("débranché".into()));
        }
        self.output.write(samples)
    }

    fn start(&mut self) -> Result<()> {
        self.output.start()
    }

    fn stop(&mut self) -> Result<()> {
        self.output.stop()
    }

    fn reset(&mut self) -> Result<()> {
        self.output.reset()
    }

    fn heard(&mut self) -> Result<Heard> {
        self.output.heard()
    }
}

struct TestOutputs {
    unplugged: bool,
}

impl Outputs for TestOutputs {
    fn open(&mut self) -> Result<Box<dyn Output>> {
        Ok(if self.unplugged {
            Box::new(Unplugged::default())
        } else {
            Box::new(Silence::default())
        })
    }

    fn changed(&mut self) -> bool {
        false
    }
}

struct Bench {
    player: Option<Player>,
    events: Receiver<Event>,
    folder: PathBuf,
    centre: Arc<AtomicU8>,
}

impl Bench {
    fn new(name: &str, start_secs: f64) -> Self {
        Self::with(name, start_secs, false, usize::MAX)
    }

    fn with(name: &str, start_secs: f64, unplugged: bool, images: usize) -> Self {
        let folder = Self::folder(name);
        write_source(&folder.join("clip.mp4"), 2);
        Self::play_from(folder, start_secs, unplugged, images)
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("palaclips-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        folder
    }

    fn play_from(folder: PathBuf, start_secs: f64, unplugged: bool, images: usize) -> Self {
        let screen = (images, Duration::ZERO);
        Self::play_on(screen, folder, start_secs, unplugged)
    }

    fn play_on(
        (lasts, takes): (usize, Duration),
        folder: PathBuf,
        start_secs: f64,
        unplugged: bool,
    ) -> Self {
        let path = folder.join("clip.mp4");
        let (sender, events) = unbounded();
        let centre: Arc<AtomicU8> = Arc::default();
        let drawn = centre.clone();
        let stage = move |_| {
            let device = warp_device();
            let size = Size::new(64, 36);
            let target = render_texture(&device, size, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            Ok(Stage {
                device: device.clone(),
                hardware: false,
                screen: Box::new(Offscreen {
                    device,
                    centre: drawn,
                    target,
                    lasts,
                    takes,
                }),
            })
        };
        let on_event = move |event| {
            let _ = sender.send(event);
        };
        let shared = Shared::new(&path, State::new(&[1.0], start_secs), Box::new(on_event));
        let player = Player::start(shared, stage, move || TestOutputs { unplugged });
        Self {
            player: Some(player.expect("player")),
            events,
            folder,
            centre,
        }
    }

    fn player(&self) -> &Player {
        self.player.as_ref().expect("player")
    }

    fn event(&self) -> Event {
        self.events.recv_timeout(PATIENCE).expect("event")
    }

    fn shown(&self) -> f64 {
        match self.event() {
            Event::Shown { at_secs } => at_secs,
            other => panic!("{other:?}"),
        }
    }

    fn centre(&self) -> u8 {
        self.centre.load(Ordering::Relaxed)
    }

    fn opened(&self) {
        self.opened_with(&[true, true]);
    }

    fn opened_with(&self, readable: &[bool]) {
        match self.event() {
            Event::Opened {
                duration_secs,
                readable_tracks,
            } => {
                assert!((duration_secs - 2.0).abs() < 0.1, "{duration_secs}");
                assert_eq!(readable_tracks, readable);
            }
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.player = None;
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_clip_opens_paused_on_its_image_then_plays_to_its_end_at_normal_speed() {
    let bench = Bench::new("player-end", 1.0);
    bench.opened();
    assert!((bench.shown() - 1.0).abs() < 0.005);
    assert_eq!(bench.player().position_secs(), 1.0);
    let started = Instant::now();
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    let took = started.elapsed().as_secs_f64();
    assert!((0.9..3.0).contains(&took), "{took}");
    assert!(
        bench.player().stats().shown > 10,
        "{:?}",
        bench.player().stats()
    );
    assert!(!bench.player().playing());
    assert!((bench.player().position_secs() - 2.0).abs() < 0.1);
    bench.player().play();
    assert!(bench.shown() < 0.01);
}

#[test]
fn a_finished_recording_plays_and_can_be_searched_like_a_replay() {
    let folder = Bench::folder("player-recording");
    let source = Source {
        container: Container::Recorded,
        ..Source::lasting(2)
    };
    source.write(&folder.join("clip.mp4"));
    let bench = Bench::play_from(folder, 1.0, false, usize::MAX);
    bench.opened();
    // Without an edit list, the lead-in of the AAC encoder moves every track by the same 21 ms.
    let of_the_moment = |asked: f64, shown: f64| (0.0..0.034).contains(&(asked - shown));
    assert!(of_the_moment(1.0, bench.shown()));
    bench.player().seek(0.5);
    assert!(of_the_moment(0.5, bench.shown()));
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    assert!((bench.player().position_secs() - 2.0).abs() < 0.1);
}

#[test]
fn seeking_shows_the_image_of_the_position_and_keeps_playing() {
    let bench = Bench::new("player-seek", 0.0);
    bench.opened();
    bench.shown();
    bench.player().play();
    bench.player().seek(1.5);
    assert!((bench.shown() - 1.5).abs() < 0.005);
    assert!(bench.player().playing());
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    bench.player().seek(1.02);
    assert!((bench.shown() - 1.0).abs() < 0.005);
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
}

#[test]
fn playing_from_the_very_end_starts_the_clip_again() {
    let bench = Bench::new("player-again", 0.0);
    bench.opened();
    bench.shown();
    bench.player().seek(50.0);
    assert!(bench.shown() > 1.9);
    bench.player().play();
    assert!(bench.shown() < 0.005);
}

#[test]
fn a_pause_holds_the_position_until_playback_resumes() {
    let bench = Bench::new("player-pause", 0.0);
    bench.opened();
    bench.shown();
    bench.player().play();
    let started = Instant::now();
    while bench.player().position_secs() < 0.2 {
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.player().pause();
    while bench.player().shared.lock().clock.running {
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    let paused = bench.player().position_secs();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(bench.player().position_secs(), paused);
    assert!(bench.events.try_recv().is_err());
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
}

#[test]
fn a_seek_during_playback_goes_on_to_the_end_with_the_same_output() {
    let bench = Bench::new("player-reseek", 0.0);
    bench.opened();
    bench.shown();
    bench.player().play();
    let started = Instant::now();
    while bench.player().position_secs() < 0.6 {
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.player().seek(1.5);
    assert!((bench.shown() - 1.5).abs() < 0.005);
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    assert!((bench.player().position_secs() - 2.0).abs() < 0.1);
    assert_eq!(bench.player().stats().outputs_opened, 1);
}

#[test]
fn a_screen_slower_than_the_clip_skips_images_instead_of_falling_behind() {
    let folder = Bench::folder("player-slow-screen");
    write_source(&folder.join("clip.mp4"), 2);
    let screen = (usize::MAX, Duration::from_millis(50));
    let bench = Bench::play_on(screen, folder, 0.0, false);
    bench.opened();
    bench.shown();
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    let stats = bench.player().stats();
    assert!(stats.skipped > 10, "{stats:?}");
    assert!(
        (54..=60).contains(&(stats.shown + stats.skipped)),
        "{stats:?}"
    );
}

#[test]
fn a_clip_without_sound_plays_at_normal_speed() {
    let folder = Bench::folder("player-mute");
    let source = Source {
        tracks: 0,
        ..Source::lasting(2)
    };
    source.write(&folder.join("clip.mp4"));
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    bench.opened_with(&[]);
    bench.shown();
    let started = Instant::now();
    bench.player().play();
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    assert!(started.elapsed() > Duration::from_millis(1_800));
    assert!((bench.player().position_secs() - 2.0).abs() < 0.1);
    bench.player().seek(1.5);
    assert!((bench.shown() - 1.5).abs() < 0.005);
}

fn playing_with_full_memory(name: &str, frames: usize) -> Bench {
    let bench = Bench::new(name, 0.0);
    bench.opened();
    bench.shown();
    let started = Instant::now();
    while bench.player().shared.lock().wants_reading() {
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.player().shared.update(|state| {
        state.voices.seek(0);
        state.voices.push(0, 0, &vec![0.2; frames * CHANNELS]);
        state.waiting_bytes = usize::MAX / 2;
        state.playing = true;
    });
    bench
}

#[test]
fn a_late_track_does_not_hold_the_others_once_the_memory_is_full() {
    let bench = playing_with_full_memory("player-late-track", RATE as usize);
    let started = Instant::now();
    while bench.player().position_secs() < 0.3 {
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn nothing_to_play_with_a_full_memory_stops_the_player_once() {
    let bench = playing_with_full_memory("player-stuck", 0);
    match bench.event() {
        Event::Failed(EngineError::ClipDamaged(detail)) => {
            assert_eq!(detail, "images and sound are too far apart in the file");
        }
        other => panic!("{other:?}"),
    }
    let after = bench.events.recv_timeout(Duration::from_millis(300));
    assert!(after.is_err(), "{after:?}");
}

#[test]
fn a_redraw_paints_the_same_image_again() {
    let bench = Bench::new("player-redraw", 1.0);
    bench.opened();
    bench.shown();
    let before = bench.player().stats().shown;
    let image = bench.centre.swap(255, Ordering::Relaxed);
    bench.player().redraw();
    let started = Instant::now();
    while bench.player().stats().shown == before {
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bench.centre(), image);
    assert_eq!(bench.player().position_secs(), 1.0);
}

#[test]
fn the_image_drawn_is_the_one_of_the_position() {
    let bench = Bench::new("player-pixels", 1.5);
    bench.opened();
    for (at_secs, level) in [(1.5, 121u8), (1.0, 0), (0.5, 121), (1.8, 205)] {
        bench.player().seek(at_secs);
        while (bench.shown() - at_secs).abs() > 0.005 {}
        let centre = bench.centre();
        assert!(centre.abs_diff(level) < 6, "{at_secs}: {centre}");
    }
}

#[test]
fn a_seek_between_reordered_images_never_shows_a_later_one() {
    let folder = Bench::folder("player-reordered");
    let source = Source {
        reordered: 2,
        ..Source::lasting(3)
    };
    source.write(&folder.join("clip.mp4"));
    let bench = Bench::play_from(folder, 0.0, false, usize::MAX);
    assert!(matches!(bench.event(), Event::Opened { .. }));
    let first = bench.shown();
    for index in 25..65 {
        let at_secs = first + f64::from(index) / 30.0;
        bench.player().seek(at_secs);
        let shown = bench.shown();
        assert!((shown - at_secs).abs() < 0.005, "{at_secs}: {shown}");
    }
}

#[test]
fn orders_given_before_the_clip_is_open_are_followed() {
    let bench = Bench::new("player-early", 0.0);
    bench.player().play();
    bench.player().seek(1.5);
    bench.opened();
    assert!((bench.shown() - 1.5).abs() < 0.005);
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    assert!((bench.player().position_secs() - 2.0).abs() < 0.1);
}

#[test]
fn the_player_may_be_used_inside_its_own_events() {
    let folder = Bench::folder("player-inside");
    let path = folder.join("clip.mp4");
    write_source(&path, 2);
    let slot: Arc<Mutex<Option<Player>>> = Arc::default();
    let own = slot.clone();
    let (sender, ended) = unbounded();
    let on_event = move |event| {
        let guard = own.lock().expect("slot");
        let player = guard.as_ref().expect("player");
        assert!(player.position_secs() >= 0.0 && player.stats().skipped < 60);
        match event {
            Event::Shown { .. } => player.play(),
            Event::Ended { .. } => sender.send(player.playing()).expect("send"),
            _ => {}
        }
    };
    let stage = |_| {
        let device = warp_device();
        let size = Size::new(64, 36);
        Ok(Stage {
            screen: Box::new(Offscreen {
                device: device.clone(),
                centre: Arc::default(),
                target: render_texture(&device, size, DXGI_FORMAT_B8G8R8A8_UNORM)?,
                lasts: usize::MAX,
                takes: Duration::ZERO,
            }),
            device,
            hardware: false,
        })
    };
    let shared = Shared::new(&path, State::new(&[1.0], 1.0), Box::new(on_event));
    let mut guard = slot.lock().expect("slot");
    let player = Player::start(shared, stage, || TestOutputs { unplugged: false });
    *guard = Some(player.expect("player"));
    drop(guard);
    assert_eq!(ended.recv_timeout(PATIENCE), Ok(false));
    let player = slot.lock().expect("slot").take();
    drop(player);
    std::fs::remove_dir_all(folder).expect("remove");
}

#[test]
fn the_player_keeps_the_gains_it_is_given() {
    let bench = Bench::new("player-gains", 0.0);
    bench.opened();
    bench.player().set_gains(&[0.25, 3.0]);
    assert_eq!(bench.player().shared.lock().gains, [0.25, 1.0]);
}

#[test]
fn a_lost_audio_device_does_not_stop_playback() {
    let bench = Bench::with("player-unplugged", 1.0, true, usize::MAX);
    bench.opened();
    bench.shown();
    bench.player().play();
    assert!(matches!(bench.event(), Event::Audible(false)));
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
    assert!((bench.player().position_secs() - 2.0).abs() < 0.1);
}

#[test]
fn only_the_last_of_many_seeks_counts() {
    let bench = Bench::new("player-burst", 0.0);
    bench.opened();
    bench.shown();
    for playing in [false, true] {
        if playing {
            bench.player().play();
        }
        for index in 0..20 {
            bench.player().seek(1.0 + f64::from(index) * 0.04);
        }
        bench.player().seek(0.7);
        let mut at = bench.shown();
        while (at - 0.7).abs() > 0.005 {
            at = bench.shown();
        }
        let position = bench.player().position_secs();
        assert!((0.7..1.2).contains(&position), "{position}");
    }
    assert!(matches!(bench.event(), Event::Ended { incomplete: false }));
}

#[test]
fn a_seek_past_the_end_stays_at_the_end() {
    let bench = Bench::new("player-past", 9.0);
    bench.opened();
    assert!(bench.shown() > 1.9);
    assert!(bench.player().position_secs() < 2.1);
    bench.player().seek(50.0);
    assert!(bench.shown() > 1.9);
    assert!(bench.player().position_secs() < 2.1);
}

#[test]
fn a_lost_screen_stops_everything_once() {
    let bench = Bench::with("player-screen", 0.0, false, 5);
    bench.opened();
    bench.shown();
    bench.player().play();
    match bench.event() {
        Event::Failed(EngineError::PlaybackScreenLost(detail)) => {
            assert_eq!(detail, "écran perdu");
        }
        other => panic!("{other:?}"),
    }
    bench.player().play();
    bench.player().seek(1.0);
    assert!(!bench.player().playing());
    let after = bench.events.recv_timeout(Duration::from_millis(300));
    assert!(after.is_err(), "{after:?}");
}

#[test]
fn a_crash_inside_the_player_is_reported() {
    let (sender, events) = unbounded();
    let shared = Shared::new(
        Path::new("clip.mp4"),
        State::new(&[], 0.0),
        Box::new(move |event| {
            let _ = sender.send(event);
        }),
    );
    let mut player = Player {
        shared: Arc::new(shared),
        threads: Vec::new(),
    };
    player
        .spawn("player-test", |_| panic!("expected by the test"))
        .expect("thread");
    assert!(matches!(
        events.recv_timeout(PATIENCE),
        Ok(Event::Failed(EngineError::PlaybackStopped("player-test")))
    ));
}

#[test]
fn an_event_may_close_the_player_that_sent_it() {
    let slot: Arc<Mutex<Option<Player>>> = Arc::default();
    let (sender, closed) = unbounded();
    let own = slot.clone();
    let on_event = move |_| {
        let player = own.lock().expect("slot").take();
        drop(player);
        let _ = sender.send(());
    };
    let shared = Shared::new(
        Path::new("absent.mp4"),
        State::new(&[], 0.0),
        Box::new(on_event),
    );
    let stage = |_| Err(EngineError::Audio("jamais ouverte".into()));
    let mut held = slot.lock().expect("slot");
    *held = Player::start(shared, stage, || TestOutputs { unplugged: false }).ok();
    assert!(held.is_some());
    drop(held);
    closed.recv_timeout(PATIENCE).expect("closed");
}

#[test]
fn a_missing_file_is_reported() {
    let (sender, events) = unbounded();
    let shared = Shared::new(
        Path::new("absent.mp4"),
        State::new(&[], 0.0),
        Box::new(move |event| {
            let _ = sender.send(event);
        }),
    );
    let stage = |_| Err(EngineError::Audio("jamais ouverte".into()));
    let _player = Player::start(shared, stage, || TestOutputs { unplugged: false });
    assert!(matches!(
        events.recv_timeout(PATIENCE),
        Ok(Event::Failed(EngineError::FileMissing))
    ));
}

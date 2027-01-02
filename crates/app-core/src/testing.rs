use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use palaclips_engine::calibrate::Calibration;
use palaclips_engine::chime::Sound;
use palaclips_engine::config::{AudioCodec, CaptureTarget, EncoderChoice};
use palaclips_engine::encode::{AdapterInfo, EncoderInfo, SoundEncoder, capture_encoders};
use palaclips_engine::events::{EngineEvent, Localized, SourceMode, TrackDescriptor, TrackKind};
use palaclips_engine::foreground::ForegroundWindow;
use palaclips_engine::library::{Clip, ClipKind, CompressCodec, CompressPlan};
use palaclips_engine::mux::{Mp4Writer, MuxStream};
use palaclips_engine::{EngineConfig, EngineError};

use crate::app::AppPaths;
use crate::compress::{Asked, CompressInput, CompressJob, JobState, PlanInput};
use crate::hotkeys::{self, Shortcut};
use crate::i18n::LanguageSetting;
use crate::notice::Notice;
use crate::shell::WindowWatch;
use crate::tray::TrayView;
use crate::view::sharing::Sharing;
use crate::{AppCore, AppEvent, Shell};

const PATIENCE: Duration = Duration::from_secs(20);

// Every encoder is really opened to know if it works: once is enough for all the tests.
static ENCODERS: LazyLock<Option<Vec<EncoderInfo>>> = LazyLock::new(|| capture_encoders().ok());

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("palaclips-app-core-tests")
        .join(format!("{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

#[derive(Debug)]
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        Self(scratch(name))
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

// As a player does: others can read it, but not move it.
pub fn hold(clip: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ_AND_WRITE: u32 = 3;
    let mut options = File::options();
    options.read(true).share_mode(SHARE_READ_AND_WRITE);
    options.open(clip).expect("held")
}

// The app may still be reading the file for its picture or its player.
pub fn delete_once_free(file: impl AsRef<Path>) {
    wait_until(|| std::fs::remove_file(&file).is_ok());
}

pub fn wait_until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub const SCREEN: SourceMode = SourceMode {
    width: 2560,
    height: 1440,
    refresh_hz: Some(240),
};

pub fn descriptors(tracks: &[(&str, TrackKind)]) -> Vec<TrackDescriptor> {
    let described = |&(title, kind): &(&str, TrackKind)| TrackDescriptor {
        title: title.into(),
        kind,
    };
    tracks.iter().map(described).collect()
}

pub fn capture_started(tracks: &[(&str, TrackKind)]) -> EngineEvent {
    capture_of(EngineConfig::default(), tracks)
}

pub fn capture_of(config: EngineConfig, tracks: &[(&str, TrackKind)]) -> EngineEvent {
    EngineEvent::CaptureStarted {
        captured_source: None,
        active_encoder: match config.video.encoder {
            EncoderChoice::Auto => EncoderChoice::Hardware,
            chosen => chosen,
        },
        source: Localized::new("source_primary_screen"),
        width: SCREEN.width,
        height: SCREEN.height,
        fps: 60,
        source_mode: SCREEN,
        tracks: descriptors(tracks),
        config: Box::new(config),
    }
}

pub fn listed_clip(name: &str, modified_ms: u64) -> Clip {
    Clip {
        path: format!("C:\\Clips\\{name}.mp4"),
        name: name.into(),
        game: String::new(),
        kind: ClipKind::Replay,
        modified_ms,
        size_bytes: 1,
        duration_secs: 30.0,
        fps: 60.0,
        tracks: Vec::new(),
        thumbnail: None,
        favorite: false,
    }
}

pub fn write_clip(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("dir")).expect("dir");
    let mut encoder = SoundEncoder::open(AudioCodec::Aac, 48_000, 2, 192).expect("aac");
    let mut packets = Vec::new();
    for chunk in vec![0.1f32; 48_000].chunks(960) {
        encoder
            .encode(chunk, &mut |packet| {
                packets.push(packet);
                Ok(())
            })
            .expect("encode");
    }
    let stream = MuxStream {
        codec_parameters: encoder.codec_parameters(),
        time_base: encoder.time_base(),
        frame_rate: None,
        title: Some("Mix".into()),
    };
    let mut writer = Mp4Writer::create(path, &[stream]).expect("writer");
    for packet in packets {
        writer.write(0, packet).expect("write");
    }
    writer.finish().expect("finish");
}

#[derive(Debug, Default)]
struct Seen {
    events: Vec<AppEvent>,
    notices: Vec<Notice>,
    sounds: Vec<Sound>,
    trays: Vec<TrayView>,
    taken: Vec<String>,
    registered: Vec<String>,
    autostart: bool,
    autostart_broken: bool,
    recycled: Vec<PathBuf>,
    recycle_refused: bool,
    recycle_loses: bool,
    recycle_holds: Option<PathBuf>,
    held: Option<File>,
    copied: Vec<Vec<PathBuf>>,
    copy_refused: bool,
    running: Vec<String>,
    screen_card: Option<AdapterInfo>,
    displays: Vec<palaclips_engine::capture::DisplayOutput>,
    followed: Option<(bool, bool)>,
    screens_read: Vec<CaptureTarget>,
    watching: Option<Sender<ForegroundWindow>>,
    refuses_notices: bool,
    refuses_to_watch: bool,
    recycle_unplugs: Option<PathBuf>,
    held_join: Option<Receiver<()>>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeShell(Arc<Mutex<Seen>>);

impl FakeShell {
    fn with<T>(&self, action: impl FnOnce(&mut Seen) -> T) -> T {
        action(&mut self.0.lock().expect("shell"))
    }

    pub fn clear(&self) {
        self.with(|seen| seen.events.clear());
    }

    pub fn events(&self) -> Vec<AppEvent> {
        self.with(|seen| seen.events.clone())
    }

    pub fn toasts(&self) -> Vec<(String, String)> {
        let told = |notice: Notice| (notice.title, notice.body);
        self.notices().into_iter().map(told).collect()
    }

    pub fn notices(&self) -> Vec<Notice> {
        self.with(|seen| seen.notices.clone())
    }

    pub fn sounds(&self) -> Vec<Sound> {
        self.with(|seen| seen.sounds.clone())
    }

    pub fn trays(&self) -> Vec<TrayView> {
        self.with(|seen| seen.trays.clone())
    }

    pub fn registered(&self) -> Vec<String> {
        self.with(|seen| seen.registered.clone())
    }

    pub fn break_autostart(&self) {
        self.with(|seen| seen.autostart_broken = true);
    }

    pub fn wait_for(&self, wanted: impl Fn(&AppEvent) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !self.events().iter().any(&wanted) {
            assert!(Instant::now() < deadline, "{:?}", self.events());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn wait_for_all(&self, count: usize, wanted: impl Fn(&AppEvent) -> bool) {
        wait_until(|| self.events().iter().filter(|event| wanted(event)).count() >= count);
    }

    pub fn take_shortcut(&self, keys: &str) {
        self.with(|seen| seen.taken.push(keys.to_owned()));
    }

    pub fn give_back_shortcuts(&self) {
        self.with(|seen| seen.taken.clear());
    }

    pub fn refuse_recycle(&self) {
        self.with(|seen| seen.recycle_refused = true);
    }

    // The recycle bin refuses while another program holds this clip: nothing can move it back.
    pub fn hold_when_recycled(&self, clip: &Path) {
        self.with(|seen| seen.recycle_holds = Some(clip.to_path_buf()));
    }

    pub fn let_go(&self) {
        self.with(|seen| seen.held = None);
    }

    // The file goes away, and Windows still answers with an error.
    pub fn lose_when_recycled(&self) {
        self.with(|seen| seen.recycle_loses = true);
    }

    pub fn recycled(&self) -> Vec<PathBuf> {
        self.with(|seen| seen.recycled.clone())
    }

    pub fn refuse_copies(&self, refused: bool) {
        self.with(|seen| seen.copy_refused = refused);
    }

    // The next video waits at its first progress until something is sent.
    pub fn hold_a_join(&self) -> Sender<()> {
        let (release, held) = channel();
        self.with(|seen| seen.held_join = Some(held));
        release
    }

    // The drive goes away with its clips while Windows moves one of them.
    pub fn unplug_when_recycled(&self, clips_dir: &Path) {
        self.with(|seen| seen.recycle_unplugs = Some(clips_dir.to_path_buf()));
    }

    pub fn copied(&self) -> Vec<Vec<PathBuf>> {
        self.with(|seen| seen.copied.clone())
    }

    pub fn refuse_notices(&self, refuses: bool) {
        self.with(|seen| seen.refuses_notices = refuses);
    }

    pub fn refuse_to_watch(&self, refuses: bool) {
        self.with(|seen| seen.refuses_to_watch = refuses);
    }

    pub fn screens_read(&self) -> Vec<CaptureTarget> {
        self.with(|seen| std::mem::take(&mut seen.screens_read))
    }

    pub fn show_the_screen_with(&self, card: Option<AdapterInfo>) {
        self.with(|seen| seen.screen_card = card);
    }

    pub fn show_displays(&self, displays: Vec<palaclips_engine::capture::DisplayOutput>) {
        self.with(|seen| seen.displays = displays);
    }

    // Whether a capture was given to follow, and whether it was of the target asked for.
    pub fn followed(&self) -> Option<(bool, bool)> {
        self.with(|seen| seen.followed.take())
    }

    pub fn launch(&self, exe: &str) {
        self.with(|seen| seen.running.push(exe.to_owned()));
    }

    pub fn close(&self, exe: &str) {
        self.with(|seen| seen.running.retain(|running| running != exe));
    }

    // False when nobody watches the windows.
    pub fn shows(&self, window: ForegroundWindow) -> bool {
        self.with(|seen| {
            let watching = seen.watching.as_ref();
            watching.is_some_and(|watching| watching.send(window).is_ok())
        })
    }

    pub fn removed_clips(&self) -> Vec<String> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                AppEvent::LibraryChanged(change) => Some(change.removed),
                _ => None,
            })
            .flatten()
            .collect()
    }
}

#[derive(Debug)]
struct FakeWatch(FakeShell);

impl WindowWatch for FakeWatch {}

impl Drop for FakeWatch {
    fn drop(&mut self) {
        self.0.with(|seen| seen.watching = None);
    }
}

impl Shell for FakeShell {
    fn emit(&self, event: &AppEvent) {
        let held = self.with(|seen| {
            seen.events.push(event.clone());
            let moved = matches!(event, AppEvent::JoinProgress(_));
            moved.then(|| seen.held_join.take()).flatten()
        });
        if let Some(held) = held {
            held.recv_timeout(PATIENCE).expect("the join is let go");
        }
    }

    fn toast(&self, notice: &Notice) -> bool {
        self.with(|seen| {
            if !seen.refuses_notices {
                seen.notices.push(notice.clone());
            }
            !seen.refuses_notices
        })
    }

    fn play(&self, sound: Sound) {
        self.with(|seen| seen.sounds.push(sound));
    }

    fn refresh_tray(&self, view: &TrayView) {
        self.with(|seen| seen.trays.push(view.clone()));
    }

    fn register_hotkey(&self, shortcut: &Shortcut) -> Result<(), String> {
        let keys = hotkeys::canonical(shortcut);
        self.with(|seen| {
            if seen.taken.contains(&keys) {
                return Err("taken".to_owned());
            }
            seen.registered.push(keys);
            Ok(())
        })
    }

    fn unregister_hotkey(&self, shortcut: &Shortcut) {
        let keys = hotkeys::canonical(shortcut);
        self.with(|seen| seen.registered.retain(|registered| *registered != keys));
    }

    fn autostart(&self) -> Result<bool, String> {
        self.with(|seen| {
            if seen.autostart_broken {
                return Err("denied".to_owned());
            }
            Ok(seen.autostart)
        })
    }

    fn set_autostart(&self, enabled: bool) -> Result<(), String> {
        self.with(|seen| {
            if seen.autostart_broken {
                return Err("denied".to_owned());
            }
            seen.autostart = enabled;
            Ok(())
        })
    }

    fn recycle_or_refuse(&self, path: &Path) -> palaclips_engine::Result<()> {
        let holds = self.with(|seen| {
            seen.held = seen.recycle_holds.as_deref().map(hold);
            seen.held.is_some()
        });
        if holds || self.with(|seen| seen.recycle_refused) {
            return Err(EngineError::NoRecycleBin);
        }
        if let Some(clips) = self.with(|seen| seen.recycle_unplugs.take()) {
            std::fs::rename(&clips, clips.with_file_name("away"))?;
            return Err(EngineError::NotRecycled("told by the test".into()));
        }
        std::fs::remove_file(path)?;
        self.with(|seen| seen.recycled.push(path.to_path_buf()));
        if self.with(|seen| seen.recycle_loses) {
            return Err(EngineError::NotRecycled("told by the test".into()));
        }
        Ok(())
    }

    fn copy_files(&self, paths: &[PathBuf]) -> palaclips_engine::Result<()> {
        if self.with(|seen| seen.copy_refused) {
            return Err(EngineError::Clipboard("refused by the test".into()));
        }
        self.with(|seen| seen.copied.push(paths.to_vec()));
        Ok(())
    }

    fn watch_windows(
        &self,
        seen: Sender<ForegroundWindow>,
    ) -> palaclips_engine::Result<Box<dyn WindowWatch>> {
        if self.with(|shell| shell.refuses_to_watch) {
            return Err(EngineError::Io(std::io::Error::other("hook")));
        }
        self.with(|shell| shell.watching = Some(seen));
        Ok(Box::new(FakeWatch(self.clone())))
    }

    fn output_adapter(&self, target: &CaptureTarget) -> Option<AdapterInfo> {
        self.with(|seen| {
            seen.screens_read.push(target.clone());
            seen.screen_card.clone()
        })
    }

    fn display_map(
        &self,
        target: &CaptureTarget,
        captured: Option<palaclips_engine::capture::ResolvedTarget>,
        same_target: bool,
    ) -> palaclips_engine::capture::DisplayMap {
        self.with(|seen| seen.followed = Some((captured.is_some(), same_target)));
        palaclips_engine::capture::DisplayMap {
            output: self.output_adapter(target),
            screens: self.with(|seen| seen.displays.clone()),
            failure: None,
        }
    }

    fn is_running(&self, exe_name: &str) -> bool {
        self.with(|seen| seen.running.iter().any(|running| running == exe_name))
    }
}

#[derive(Debug)]
pub struct TestApp {
    pub core: Arc<AppCore>,
    pub shell: FakeShell,
    pub dir: Scratch,
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.core.shutdown();
        let deadline = Instant::now() + PATIENCE;
        while Arc::strong_count(&self.core) > 1 && !std::thread::panicking() {
            assert!(Instant::now() < deadline, "the app is still held");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

pub fn compress_job(id: u32, asked: Option<Asked>, state: JobState) -> CompressJob {
    CompressJob {
        id,
        source: r"C:\Clips\ace.mp4".into(),
        target_bytes: 20_000_000,
        codec: CompressCodec::H264,
        plan: CompressPlan {
            width: 1920,
            height: 1080,
            fps: 60,
            video_kbps: 4_000,
            audio_kbps: 128,
            audio_tracks: 1,
            copy_bytes: None,
        },
        asked,
        state,
    }
}

impl TestApp {
    pub fn new(name: &str) -> Self {
        let dir = Scratch::new(name);
        let shell = FakeShell::default();
        let (core, problem) =
            AppCore::load(Box::new(shell.clone()), AppPaths::Inside(dir.to_path_buf()));
        assert!(problem.is_none());
        core.encoders_cache().clone_from(&ENCODERS);
        core.update(|settings| {
            settings.language = LanguageSetting::Fr;
            settings.engine.storage.clips_dir = Some(dir.join("clips"));
        })
        .expect("settings");
        shell.clear();
        Self { core, shell, dir }
    }

    pub fn with_engine(name: &str) -> Self {
        let app = Self::new(name);
        app.start_engine();
        app.open_library();
        app.shell.clear();
        app
    }

    pub fn use_encoders(&self, encoders: Vec<EncoderInfo>) {
        *self.core.encoders_cache() = Some(encoders);
    }

    pub fn use_software_encoders(&self) {
        let mut encoders = self.core.encoders_cache();
        encoders.as_mut().expect("encoders").retain(|e| !e.hardware);
    }

    pub fn start_engine(&self) {
        self.core
            .update(|settings| settings.engine.replay.arm_on_startup = false)
            .expect("settings");
        self.core.start_engine().expect("engine");
    }

    pub fn receive(&self, event: EngineEvent) {
        self.core.receive(event);
    }

    // A real one plays a sound and listens to the microphone.
    pub fn calibrate(
        &self,
        measure: impl FnOnce() -> palaclips_engine::Result<Calibration>,
    ) -> Result<Calibration, Localized> {
        self.core.calibrate_with(measure)
    }

    #[cfg(test)]
    pub fn break_library(&self) {
        rusqlite::Connection::open(self.dir.join("library.db"))
            .and_then(|library| library.execute_batch("DROP TABLE clips"))
            .expect("break the library");
    }

    // The changes still waiting are delivered by another thread, which holds the app weakly until it ends.
    pub fn stop_watching(&self) {
        let holders = Arc::weak_count(&self.core);
        let watch = self.core.library_watch.lock().expect("watch").take();
        if watch.is_some() {
            drop(watch);
            wait_until(|| Arc::weak_count(&self.core) < holders);
        }
    }

    pub fn lose_clips_dir(&self) {
        self.stop_watching();
        std::fs::rename(self.clips_dir(), self.dir.join("away")).expect("move away");
    }

    pub fn find_clips_dir(&self) {
        std::fs::rename(self.dir.join("away"), self.clips_dir()).expect("move back");
    }

    pub fn clips_dir(&self) -> PathBuf {
        self.dir.join("clips")
    }

    pub fn open_library(&self) {
        self.core.open_library().expect("library");
    }

    pub fn running_export(&self, id: u32) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        let running = crate::export::Running {
            cancel: cancel.clone(),
            output: PathBuf::new(),
            replaces: false,
        };
        let mut exports = self.core.exports.lock().expect("exports");
        exports.insert(id, running);
        cancel
    }

    // Nothing works on it: the test says how it moves.
    pub fn held_job(&self, source: &str, state: JobState) -> CompressJob {
        self.held(source, None, state)
    }

    pub fn held_copy(&self, source: &str, state: JobState) -> CompressJob {
        self.held(source, Sharing::started(true).asked(), state)
    }

    fn held(&self, source: &str, asked: Option<Asked>, state: JobState) -> CompressJob {
        let mut queue = self.core.compress.lock().expect("queue");
        queue.worker = true;
        queue.next += 1;
        let job = CompressJob {
            id: queue.next,
            source: source.into(),
            target_bytes: 10_000_000,
            codec: CompressCodec::H264,
            plan: CompressPlan {
                width: 1280,
                height: 720,
                fps: 60,
                video_kbps: 1_000,
                audio_kbps: 128,
                audio_tracks: 1,
                copy_bytes: None,
            },
            asked,
            state,
        };
        let request = CompressInput {
            source: PlanInput {
                path: self.dir.join(source).to_string_lossy().into_owned(),
                target_bytes: job.target_bytes,
                codec: job.codec,
                all_tracks: false,
                audio: None,
                start_secs: 0.0,
                end_secs: None,
            },
            plan: job.plan.clone(),
            asked,
        };
        queue.requests.insert(job.id, request);
        queue.jobs.push(job.clone());
        job
    }

    pub fn move_job(&self, id: u32, state: JobState) -> CompressJob {
        let mut queue = self.core.compress.lock().expect("queue");
        let mut jobs = queue.jobs.iter_mut();
        let job = jobs.find(|job| job.id == id).expect("job");
        job.state = state;
        job.clone()
    }

    pub fn video_clip(&self, name: &str) -> PathBuf {
        self.copy_of("blank.mp4", name)
    }

    pub fn video_clip_with_sound(&self, name: &str) -> PathBuf {
        self.copy_of("blank-with-sound.mp4", name)
    }

    fn copy_of(&self, fixture: &str, name: &str) -> PathBuf {
        let path = self.clips_dir().join("Jeu").join(format!("{name}.mp4"));
        std::fs::create_dir_all(path.parent().expect("dir")).expect("dir");
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let video = fixtures.join(fixture);
        std::fs::copy(video, &path).expect("copy");
        path
    }

    // As long as asked, without taking that room on the disk.
    pub fn large_clip(&self, name: &str, bytes: u64) -> PathBuf {
        let path = self.clip(name);
        let marked = std::process::Command::new("fsutil")
            .args(["sparse", "setflag"])
            .arg(&path)
            .output()
            .expect("fsutil");
        assert!(marked.status.success(), "{marked:?}");
        let file = std::fs::OpenOptions::new().write(true).open(&path);
        file.expect("clip").set_len(bytes).expect("length");
        path
    }

    pub fn clip(&self, name: &str) -> PathBuf {
        let path = self
            .clips_dir()
            .join("Jeu")
            .join(format!("app-core-{name}.mp4"));
        write_clip(&path);
        path
    }
}

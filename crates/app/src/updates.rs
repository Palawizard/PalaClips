use std::cell::RefCell;
use std::convert::Infallible;
use std::error::Error;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use palaclips_app_core::updates::{AvailableUpdate, CHECK_EVERY, should_announce};
use palaclips_app_core::view::destination::Section;
use palaclips_app_core::view::settings::updates::{Step, UpdateState};
use palaclips_app_core::{AppCore, internal_error};
use palaclips_engine::events::Localized;
use palaclips_engine::paths;
use semver::Version;

use self::feed::{Release, Source};
use self::problem::Problem;
use self::signature::{Key, Verified};
use crate::draft::Owner;
use crate::{app, program, window};

mod download;
mod feed;
mod problem;
mod signature;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;

const FOLDER: &str = "updates";
const THREAD: &str = "palaclips-updates";
const QUIET_UPDATE: [&str; 2] = ["/P", "/UPDATE"];
const OPEN_AFTERWARDS: &str = "/R";

// Gives the exit code of the installer, if PalaClips is still there to read it.
type Run = Box<dyn Fn(&Verified) -> io::Result<Option<i32>> + Send + Sync>;

thread_local! {
    static UPDATES: RefCell<Option<Arc<Updates>>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct State {
    shown: UpdateState,
    release: Option<Release>,
}

pub struct Updates {
    core: Arc<AppCore>,
    source: Source,
    run: Run,
    state: Mutex<State>,
    #[cfg(test)]
    working: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

pub fn start(core: &Arc<AppCore>) {
    let source = match official() {
        Ok(source) => source,
        Err(error) => {
            tracing::warn!(%error, "mises à jour indisponibles");
            return;
        }
    };
    let updates = Updates::new(core, source, Box::new(run_installer));
    updates.watch();
    UPDATES.set(Some(updates));
}

pub fn current() -> Option<Arc<Updates>> {
    UPDATES.with_borrow(Clone::clone)
}

#[cfg(test)]
pub fn set_in_a_test(updates: Option<Arc<Updates>>) {
    UPDATES.set(updates);
}

fn official() -> Result<Source, Box<dyn Error>> {
    let folder = paths::track_cache_dir()?.with_file_name(FOLDER);
    let version = Version::parse(program::VERSION)?;
    let key = Key::of_this_build().ok_or("clé des mises à jour illisible")?;
    Ok(Source::new(key, version, folder))
}

fn run_installer(installer: &Verified) -> io::Result<Option<i32>> {
    // Opened by the installer, the app would no longer know the folder of a test.
    let opens = paths::isolated_dir().is_none();
    let mut command = quietly(installer.path(), opens);
    Ok(command.spawn()?.wait()?.code())
}

fn quietly(installer: &Path, opens_afterwards: bool) -> Command {
    let mut command = Command::new(installer);
    command.args(QUIET_UPDATE);
    if opens_afterwards {
        command.arg(OPEN_AFTERWARDS);
    }
    command
}

impl Updates {
    pub fn new(core: &Arc<AppCore>, source: Source, run: Run) -> Arc<Self> {
        Arc::new(Self {
            core: core.clone(),
            source,
            run,
            state: Mutex::default(),
            #[cfg(test)]
            working: Mutex::default(),
        })
    }

    pub fn shown(&self) -> UpdateState {
        self.state().shown.clone()
    }

    pub fn check(self: &Arc<Self>) {
        if self.begin(Step::Checking) {
            self.work(|updates| {
                let answer = updates.look().map_err(|problem| noted(&problem));
                updates.ended(answer.err(), Told::OnThePage);
            });
        }
    }

    pub fn install(self: &Arc<Self>) -> Result<(), Localized> {
        self.core.allow_update()?;
        let release = self.state().release.clone();
        let release = release.ok_or_else(|| Localized::new("update_none"))?;
        let downloading = Step::Downloading {
            received: 0,
            total: None,
        };
        if self.begin(downloading) {
            self.work(move |updates| {
                let Err(error) = updates.install_now(&release);
                updates.ended(Some(error), Told::EvenWithoutAWindow);
            });
        }
        Ok(())
    }

    // The app goes on as long as the installer has not closed it: whatever fails, it still records.
    fn install_now(&self, release: &Release) -> Result<Infallible, Localized> {
        tracing::info!(version = %release.version, "téléchargement de la mise à jour");
        let ready = self.ready(release).map_err(|problem| noted(&problem))?;
        self.core.allow_update()?;
        self.goes_to(Step::Installing);
        tracing::info!(version = %release.version, "installation de la mise à jour");
        let ended = (self.run)(&ready).map_or_else(Problem::NotStarted, Problem::Stopped);
        Err(noted(&ended))
    }

    fn ready(&self, release: &Release) -> Result<Verified, Problem> {
        let mut last = None;
        let path = download::installer(&self.source, release, |received, total| {
            let percent = total.and_then(|total| (received * 100).checked_div(total));
            if percent != last {
                last = percent;
                self.goes_to(Step::Downloading { received, total });
            }
        })?;
        signature::verified(path, &release.signature, &release.version, &self.source.key)
    }

    fn look(&self) -> Result<(), Problem> {
        let found = self.source.newer();
        let found = found.inspect_err(|_| self.state().shown.checked = false)?;
        let version = found.as_ref().map(|release| release.version.to_string());
        let mut state = self.state();
        let known = state.shown.available.as_ref();
        let known = known.map(|update| update.version.as_str());
        let announced = version.filter(|version| should_announce(Some(version), known));
        state.shown.checked = true;
        state.shown.available = found.as_ref().map(|release| {
            AvailableUpdate::new(&release.version.to_string(), release.notes.as_deref())
        });
        state.release = found;
        drop(state);
        if let Some(version) = announced {
            self.core.announce_update(&version);
        }
        Ok(())
    }

    fn watch(self: &Arc<Self>) {
        self.work(|updates| {
            download::clean(&updates.source.folder);
            loop {
                if let Err(error) = updates.look() {
                    tracing::warn!(%error, "recherche de mise à jour impossible");
                }
                redraw();
                std::thread::sleep(CHECK_EVERY);
            }
        });
    }

    fn begin(&self, step: Step) -> bool {
        let mut state = self.state();
        let free = state.shown.step == Step::Idle;
        if free {
            state.shown.step = step;
        }
        free
    }

    fn goes_to(&self, step: Step) {
        self.state().shown.step = step;
        redraw();
    }

    fn ended(&self, error: Option<Localized>, told: Told) {
        self.goes_to(Step::Idle);
        if let Some(error) = error {
            self.tell(error, told);
        }
    }

    fn tell(&self, error: Localized, told: Told) {
        let core = self.core.clone();
        app::before_leaving(move || match window::page() {
            Some(page) => {
                page.fail_from(Owner::Settings(Section::General), error);
                page.settings().refresh();
            }
            None if told == Told::EvenWithoutAWindow => core.tell_without_a_window(&[], &error),
            None => {}
        });
    }

    fn work(self: &Arc<Self>, work: impl FnOnce(&Self) + Send + 'static) {
        let updates = self.clone();
        #[cfg(test)]
        let home = crate::testing::main_thread::home();
        let spawned = std::thread::Builder::new()
            .name(THREAD.into())
            .spawn(move || {
                #[cfg(test)]
                crate::testing::main_thread::join(home);
                if catch_unwind(AssertUnwindSafe(|| work(&updates))).is_err() {
                    tracing::error!("la mise à jour a paniqué");
                    updates.ended(Some(internal_error()), Told::OnThePage);
                }
            });
        match spawned {
            #[cfg(test)]
            Ok(thread) => self.working.lock().expect("threads").push(thread),
            #[cfg(not(test))]
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, "fil des mises à jour non démarré");
                self.ended(Some(internal_error()), Told::OnThePage);
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Told {
    OnThePage,
    EvenWithoutAWindow,
}

fn noted(problem: &Problem) -> Localized {
    tracing::warn!(error = %problem, "mise à jour impossible");
    problem.localized()
}

fn redraw() {
    app::on_main_thread(|| window::with_page(|page| page.settings().refresh()));
}

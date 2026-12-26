use std::rc::Rc;
use std::time::Duration;

use palaclips_app_core::view::cut::Cut;
use palaclips_app_core::view::extract::Extract;
use palaclips_app_core::view::zoom::Zoom;
use palaclips_engine::events::Localized;
use slint::Timer;

use super::state::{ClipToPlay, Opened};
use super::{PlayerPage, on_player};
use crate::page::end_typing;
use crate::window;
use crate::worker::noted;

const NEXT_LOOK: Duration = Duration::from_millis(100);

// Where someone was in a clip when its extract took its place.
#[derive(Debug, Clone)]
pub struct Origin {
    pub path: String,
    duration: f64,
    position: f64,
    zoom: Zoom,
    cut: Cut,
    extract: Extract,
    before: Option<Box<Self>>,
}

impl Origin {
    fn of(opened: &Opened) -> Self {
        Self {
            path: opened.clip.path.clone(),
            duration: opened.duration,
            position: opened.position(),
            zoom: opened.zoom,
            cut: opened.cut,
            extract: opened.extract.clone(),
            before: opened.origin.clone(),
        }
    }

    fn restore(self, opened: &mut Opened) {
        opened.duration = self.duration;
        opened.cut = self.cut;
        opened.extract = self.extract;
        opened.origin = self.before;
        opened.seek(self.position);
        opened.zoom = self.zoom;
    }
}

#[derive(Debug, Clone, Copy)]
enum Turn {
    Extract,
    Original,
    Replaced,
}

impl PlayerPage {
    pub(super) fn show_extract(&self, opened: &Opened) {
        let turn = if opened.export.replaced {
            Turn::Replaced
        } else {
            Turn::Extract
        };
        if let Some(path) = opened.export.path.clone() {
            self.turn(opened.id, path, turn);
        }
    }

    // Windows does not move a file that the player still reads.
    pub fn release(&self, path: &str) {
        if self.path().as_deref() != Some(path) {
            return;
        }
        self.save_mix();
        self.reading.take();
        if let Some(opened) = &mut *self.opened.borrow_mut() {
            opened.released = true;
            self.stop_reading(opened);
        }
        self.draw();
    }

    pub(super) fn take_back(&self, opened: &mut Opened, replaced: bool) {
        if !std::mem::take(&mut opened.released) {
            return;
        }
        let id = opened.id;
        if replaced {
            return self.turn(id, opened.clip.path.clone(), Turn::Replaced);
        }
        // The clip is borrowed by whoever says that the export ended.
        Timer::single_shot(Duration::ZERO, move || {
            on_player(id, |page| {
                page.place();
                page.read_waves();
            });
        });
    }

    pub(super) fn back_to_original(&self) {
        let opened = self.opened.borrow();
        if let Some(opened) = &*opened
            && let Some(origin) = &opened.origin
        {
            self.turn(opened.id, origin.path.clone(), Turn::Original);
        }
    }

    fn turn(&self, id: u64, path: String, turn: Turn) {
        self.worker.run(
            move |core| noted(ClipToPlay::read(core, &path, false), &path),
            move |found| on_player(id, |page| page.turned(found, turn)),
        );
    }

    fn turned(self: &Rc<Self>, found: Result<ClipToPlay, Localized>, turn: Turn) {
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                self.place();
                // It stopped when the player let go of the clip.
                if self.reading.borrow().is_none() {
                    self.read_waves();
                }
                return self.tell(error);
            }
        };
        end_typing(&self.ui);
        let mut borrowed = self.opened.borrow_mut();
        let Some(opened) = &mut *borrowed else {
            return;
        };
        // What the mouse holds belongs to the clip on the page: it changes once the mouse lets go.
        if opened.scrub.scrubbing() {
            let id = opened.id;
            let again = move || on_player(id, |page| page.turned(Ok(found), turn));
            return Timer::single_shot(NEXT_LOOK, again);
        }
        let left = match turn {
            Turn::Extract => Some(Origin::of(opened)),
            Turn::Original | Turn::Replaced => opened.origin.as_deref().cloned(),
        };
        if matches!(turn, Turn::Replaced) {
            // Chosen on tracks that the file may not have any more.
            opened.mix_unsaved = false;
        }
        let (warnings, error) = (opened.export.warnings.clone(), opened.export.error.clone());
        let told = opened.error.take();
        drop(borrowed);
        let path = found.clip.path.clone();
        self.replace(found, |opened| match (turn, left) {
            (Turn::Extract | Turn::Replaced, left) => {
                opened.export.path = Some(opened.clip.path.clone());
                opened.export.replaced = matches!(turn, Turn::Replaced);
                opened.export.warnings = warnings;
                opened.export.error = error;
                opened.error = told;
                opened.origin = left.map(Box::new);
            }
            (Turn::Original, Some(origin)) => origin.restore(opened),
            (Turn::Original, None) => {}
        });
        window::with_page(|page| page.clip_turned_into(&path));
    }
}

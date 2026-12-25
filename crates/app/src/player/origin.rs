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
    ToExtract,
    ToOrigin,
}

impl PlayerPage {
    pub(super) fn show_extract(&self, opened: &Opened) {
        if let Some(path) = opened.export.path.clone() {
            self.turn(opened.id, path, Turn::ToExtract);
        }
    }

    pub(super) fn back_to_original(&self) {
        let opened = self.opened.borrow();
        if let Some(opened) = &*opened
            && let Some(origin) = &opened.origin
        {
            self.turn(opened.id, origin.path.clone(), Turn::ToOrigin);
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
            Err(error) => return self.tell(error),
        };
        end_typing(&self.ui);
        let borrowed = self.opened.borrow();
        let Some(opened) = &*borrowed else {
            return;
        };
        // What the mouse holds belongs to the clip on the page: it changes once the mouse lets go.
        if opened.scrub.scrubbing() {
            let id = opened.id;
            let again = move || on_player(id, |page| page.turned(Ok(found), turn));
            return Timer::single_shot(NEXT_LOOK, again);
        }
        let left = match turn {
            Turn::ToExtract => Some(Origin::of(opened)),
            Turn::ToOrigin => opened.origin.as_deref().cloned(),
        };
        let warnings = opened.export.warnings.clone();
        drop(borrowed);
        self.replace(found, |opened| match (turn, left) {
            (Turn::ToExtract, left) => {
                opened.export.path = Some(opened.clip.path.clone());
                opened.export.warnings = warnings;
                opened.origin = left.map(Box::new);
            }
            (Turn::ToOrigin, Some(origin)) => origin.restore(opened),
            (Turn::ToOrigin, None) => {}
        });
    }
}

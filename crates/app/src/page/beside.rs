use std::rc::Rc;

use palaclips_app_core::AppCore;
use palaclips_app_core::view::destination::Destination;
use palaclips_app_core::view::navigation::Move;
use palaclips_engine::events::Localized;
use palaclips_engine::library::ClipQuery;

use super::Page;
use crate::player::ClipToPlay;
use crate::window;
use crate::worker::noted;

impl Page {
    // The clips follow each other as the gallery lists them.
    pub(super) fn open_beside(&self, step: i32) {
        let Some(path) = self.player.path() else {
            return;
        };
        let query = self.gallery.query();
        let asked = self.next_asked();
        self.worker.run(
            move |core| noted(beside(core, &query, &path, step), &path),
            move |found| window::with_page(|page| page.beside_found(asked, found)),
        );
    }

    fn beside_found(self: &Rc<Self>, asked: u64, found: Result<Option<ClipToPlay>, Localized>) {
        if asked != self.asked.get() || !self.player.is_open() {
            return;
        }
        match found {
            Ok(None) => {}
            Ok(Some(found)) => {
                let destination = Destination::clip(&found.clip.path);
                self.navigation.borrow_mut().open(&destination, Move::Visit);
                self.player.go_on_with(found);
                self.show_target();
            }
            Err(error) => self.fail(error),
        }
    }
}

fn beside(
    core: &AppCore,
    query: &ClipQuery,
    path: &str,
    step: i32,
) -> Result<Option<ClipToPlay>, Localized> {
    let plays = core.player().play_on_click;
    let beside = core.clip_beside(query, path, step as isize)?;
    beside
        .map(|path| ClipToPlay::read(core, &path, plays))
        .transpose()
}

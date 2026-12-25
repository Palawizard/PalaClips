use std::rc::Rc;
use std::time::Duration;

use palaclips_app_core::i18n::text;
use palaclips_app_core::view::format::percent;
use palaclips_app_core::view::mix::{Loudness, player_gains};

use super::PlayerPage;
use super::state::Opened;
use crate::ui::Player as Shown;
use crate::wiring::{after, handler, with};

const VOLUME_PAUSE: Duration = Duration::from_millis(400);

impl PlayerPage {
    pub(super) fn connect_volume(self: &Rc<Self>, shown: &Shown<'_>) {
        shown.on_toggle_sound(handler(self, |page| {
            page.set_loudness(page.loudness.get().turned());
        }));
        let page = Rc::downgrade(self);
        shown.on_set_overall_volume(move |percent| {
            with(&page, |page| page.set_loudness(Loudness::at(percent)));
        });
    }

    pub(super) fn set_loudness(&self, loudness: Loudness) {
        self.loudness.set(loudness);
        self.change(|opened| self.play_the_mix(opened));
        after(&self.itself, &self.timers.volume, VOLUME_PAUSE, |page| {
            page.save_volume();
        });
    }

    pub(super) fn gains(&self, opened: &Opened) -> Vec<f32> {
        let heard = opened.heard(self.core.player());
        player_gains(&heard.tracks, self.loudness.get())
    }

    pub(super) fn play_the_mix(&self, opened: &Opened) {
        opened.media.set_gains(&self.gains(opened));
    }

    pub(super) fn show_loudness(&self, shown: &Shown<'_>) {
        let (loudness, language) = (self.loudness.get(), self.core.language());
        let spoken = percent(language, loudness.percent.into(), 0);
        shown.set_overall_volume(loudness.percent.into());
        shown.set_overall_percent(spoken.into());
        shown.set_muted(loudness.muted);
        shown.set_silent(loudness.is_silent());
        shown.set_mute_label(text(language, loudness.mute_key()).into());
    }

    fn unsaved_volume(&self) -> Option<u8> {
        self.timers.volume.stop();
        let percent = self.loudness.get().percent;
        (percent != self.core.player().volume).then_some(percent)
    }

    pub(super) fn save_volume(&self) {
        if let Some(percent) = self.unsaved_volume() {
            self.keep(move |player| player.volume = percent);
        }
    }

    pub(super) fn save_volume_now(&self) {
        if let Some(percent) = self.unsaved_volume() {
            let saved = self
                .core
                .update(|settings| settings.player.volume = percent);
            if let Err(error) = saved {
                self.core.keep_failure(error);
            }
        }
    }
}

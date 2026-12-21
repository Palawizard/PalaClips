use palaclips_app_core::view::scrub::ScrubMedia;
use palaclips_engine::player::Player;

pub trait Playback: Send {
    fn play(&self);
    fn pause(&self);
    fn seek(&self, seconds: f64);
    fn set_gains(&self, gains: &[f32]);
    fn redraw(&self);
    fn playing(&self) -> bool;
    fn position(&self) -> f64;
}

impl Playback for Player {
    fn play(&self) {
        self.play();
    }

    fn pause(&self) {
        self.pause();
    }

    fn seek(&self, seconds: f64) {
        self.seek(seconds);
    }

    fn set_gains(&self, gains: &[f32]) {
        self.set_gains(gains);
    }

    fn redraw(&self) {
        self.redraw();
    }

    fn playing(&self) -> bool {
        self.playing()
    }

    fn position(&self) -> f64 {
        self.position_secs()
    }
}

// Between two players, or once one has failed, the place in the clip is kept here.
#[derive(Default)]
pub struct Media {
    player: Option<Box<dyn Playback>>,
    kept: f64,
}

impl Media {
    pub fn start(&mut self, player: Box<dyn Playback>) {
        self.player = Some(player);
    }

    pub fn stop(&mut self) -> Option<Box<dyn Playback>> {
        self.kept = self.position();
        self.player.take()
    }

    pub fn is_open(&self) -> bool {
        self.player.is_some()
    }

    pub fn position(&self) -> f64 {
        self.player
            .as_ref()
            .map_or(self.kept, |player| player.position())
    }

    pub fn play(&self) {
        self.tell(Playback::play);
    }

    pub fn pause(&self) {
        self.tell(Playback::pause);
    }

    pub fn redraw(&self) {
        self.tell(Playback::redraw);
    }

    pub fn set_gains(&self, gains: &[f32]) {
        self.tell(|player| player.set_gains(gains));
    }

    fn tell(&self, order: impl FnOnce(&(dyn Playback + 'static))) {
        if let Some(player) = &self.player {
            order(&**player);
        }
    }
}

impl ScrubMedia for Media {
    fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(|player| player.playing())
    }

    fn hold(&mut self) {
        self.pause();
    }

    // The page draws the position of the scrub itself.
    fn paint(&mut self, _: f64) {}

    fn seek(&mut self, seconds: f64) -> bool {
        self.kept = seconds;
        self.tell(|player| player.seek(seconds));
        self.is_open()
    }

    fn release(&mut self, resume: bool) {
        if resume {
            self.play();
        }
    }
}

use std::rc::Rc;

use palaclips_app_core::view::destination::View;
use palaclips_engine::engine::LevelRate;
use palaclips_engine::events::EngineEvent;

use crate::audio::AudioPage;
use crate::capture::CapturePage;
use crate::compress::CompressPage;
use crate::gallery::GalleryPage;
use crate::settings::SettingsPage;
use crate::status::StatusPage;

// What the window asks of each page of the rail.
pub trait Part {
    fn view(&self) -> View;
    fn show(&self);
    fn hide(&self);
    fn refresh(&self);
    fn receive(&self, _: &EngineEvent) {}
    fn set_rate(&self, _: LevelRate) {}
}

impl Part for Rc<StatusPage> {
    fn view(&self) -> View {
        View::Status
    }

    fn show(&self) {
        StatusPage::show(self);
    }

    fn hide(&self) {
        StatusPage::hide(self);
    }

    fn refresh(&self) {
        StatusPage::refresh(self);
    }

    fn receive(&self, event: &EngineEvent) {
        StatusPage::receive(self, event);
    }
}

impl Part for Rc<GalleryPage> {
    fn view(&self) -> View {
        View::Gallery
    }

    fn show(&self) {
        GalleryPage::show(self);
    }

    fn hide(&self) {
        GalleryPage::hide(self);
    }

    fn refresh(&self) {
        GalleryPage::refresh(self);
    }
}

impl Part for Rc<CapturePage> {
    fn view(&self) -> View {
        View::Capture
    }

    fn show(&self) {
        CapturePage::show(self);
    }

    fn hide(&self) {
        CapturePage::hide(self);
    }

    fn refresh(&self) {
        CapturePage::refresh(self);
    }

    fn set_rate(&self, rate: LevelRate) {
        CapturePage::set_rate(self, rate);
    }
}

impl Part for Rc<AudioPage> {
    fn view(&self) -> View {
        View::Audio
    }

    fn show(&self) {
        AudioPage::show(self);
    }

    fn hide(&self) {
        AudioPage::hide(self);
    }

    fn refresh(&self) {
        AudioPage::refresh(self);
    }

    fn receive(&self, event: &EngineEvent) {
        AudioPage::receive(self, event);
    }

    fn set_rate(&self, rate: LevelRate) {
        AudioPage::set_rate(self, rate);
    }
}

impl Part for Rc<CompressPage> {
    fn view(&self) -> View {
        View::Compress
    }

    fn show(&self) {
        CompressPage::show(self);
    }

    fn hide(&self) {
        CompressPage::hide(self);
    }

    fn refresh(&self) {
        CompressPage::refresh(self);
    }
}

impl Part for Rc<SettingsPage> {
    fn view(&self) -> View {
        View::Settings
    }

    fn show(&self) {
        SettingsPage::show(self);
    }

    fn hide(&self) {
        SettingsPage::hide(self);
    }

    fn refresh(&self) {
        SettingsPage::refresh(self);
    }

    fn receive(&self, event: &EngineEvent) {
        SettingsPage::receive(self, event);
    }

    fn set_rate(&self, rate: LevelRate) {
        SettingsPage::set_rate(self, rate);
    }
}

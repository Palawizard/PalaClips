use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use slint::Image;

use crate::icons::Pixels;
use crate::worker::Worker;
use crate::{desktop, window};

#[derive(Default)]
struct Known {
    asked: HashSet<u32>,
    icon: Option<Image>,
}

// By exe name in lower case. An icon that could not be read is asked again to the next process of its application.
pub struct AppIcons {
    worker: Rc<Worker>,
    known: RefCell<HashMap<String, Known>>,
}

impl AppIcons {
    pub fn new(worker: &Rc<Worker>) -> Rc<Self> {
        Rc::new(Self {
            worker: worker.clone(),
            known: RefCell::default(),
        })
    }

    // An empty image until the icon is there, and for an application without one.
    pub fn get(&self, exe: &str) -> Image {
        let known = self.known.borrow();
        let icon = known.get(&exe.to_lowercase());
        icon.and_then(|known| known.icon.clone())
            .unwrap_or_default()
    }

    pub fn ask(&self, exe: &str, process_id: u32) {
        let exe = exe.to_lowercase();
        let mut known = self.known.borrow_mut();
        let icon = known.entry(exe.clone()).or_default();
        let first = icon.asked.is_empty();
        if icon.icon.is_some() || !icon.asked.insert(process_id) {
            return;
        }
        drop(known);
        let about = exe.clone();
        self.worker.run(
            move |_| {
                let icon = desktop::icon(process_id);
                if icon.is_none() && first {
                    tracing::info!(exe = about, "icône de l'appli non lue");
                }
                icon
            },
            move |icon| window::with_page(|page| page.icon_read(exe, icon)),
        );
    }

    pub fn read(&self, exe: String, icon: Option<Pixels>) {
        if let Some(icon) = icon {
            self.known.borrow_mut().entry(exe).or_default().icon = Some(Image::from_rgba8(icon));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use palaclips_app_core::testing::TestApp;
    use slint::SharedPixelBuffer;

    use super::*;

    #[test]
    fn an_icon_that_was_not_read_is_asked_once_to_each_process() {
        let app = TestApp::new("app-icons");
        let worker = Rc::new(Worker::start(&app.core).expect("worker"));
        let icons = AppIcons::new(&worker);
        let asked = || {
            assert!(worker.wait(Duration::from_secs(20)));
            desktop::icons_asked(41_001..=41_003)
        };
        icons.ask("Mumble.exe", 41_001);
        icons.ask("mumble.exe", 41_001);
        assert_eq!(asked(), [41_001]);
        icons.read("mumble.exe".into(), None);
        assert_eq!(icons.get("Mumble.exe").size().width, 0);
        icons.ask("Mumble.exe", 41_002);
        icons.ask("Mumble.exe", 41_001);
        assert_eq!(asked(), [41_001, 41_002]);
        icons.read("mumble.exe".into(), Some(SharedPixelBuffer::new(16, 16)));
        assert_eq!(icons.get("MUMBLE.exe").size().width, 16);
        icons.ask("Mumble.exe", 41_003);
        assert_eq!(asked(), [41_001, 41_002]);
    }
}

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use slint::Image;

use crate::icons::Pixels;
use crate::worker::Worker;
use crate::{desktop, window};

// Read once per application, by exe name in lower case, for as long as the window lives.
pub struct AppIcons {
    worker: Rc<Worker>,
    known: RefCell<HashMap<String, Option<Image>>>,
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
        known
            .get(&exe.to_lowercase())
            .cloned()
            .flatten()
            .unwrap_or_default()
    }

    pub fn ask(&self, exe: &str, process_id: u32) {
        let exe = exe.to_lowercase();
        if self.known.borrow().contains_key(&exe) {
            return;
        }
        self.known.borrow_mut().insert(exe.clone(), None);
        self.worker.run(
            move |_| desktop::icon(process_id),
            move |icon| window::with_page(|page| page.icon_read(exe, icon)),
        );
    }

    pub fn read(&self, exe: String, icon: Option<Pixels>) {
        let icon = icon.map(Image::from_rgba8);
        self.known.borrow_mut().insert(exe, icon);
    }
}

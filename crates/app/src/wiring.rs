use std::rc::{Rc, Weak};
use std::time::Duration;

use slint::{Timer, TimerMode};

pub fn with<P>(page: &Weak<P>, action: impl FnOnce(&Rc<P>)) {
    if let Some(page) = page.upgrade() {
        action(&page);
    }
}

pub fn handler<P: 'static>(page: &Rc<P>, action: impl Fn(&Rc<P>) + 'static) -> impl Fn() + 'static {
    let page = Rc::downgrade(page);
    move || with(&page, &action)
}

pub fn indexed<P: 'static>(page: &Rc<P>, action: fn(&Rc<P>, usize)) -> impl Fn(i32) + 'static {
    let page = Rc::downgrade(page);
    move |index| with(&page, |page| action(page, index as usize))
}

pub fn after<P: 'static>(page: &Weak<P>, timer: &Timer, pause: Duration, action: fn(&Rc<P>)) {
    let page = page.clone();
    timer.start(TimerMode::SingleShot, pause, move || with(&page, action));
}

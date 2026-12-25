use std::rc::Rc;

use slint::language::PointerScrollEvent;

use super::PlayerPage;
use super::playback::edge_of;
use crate::ui::Player as Shown;
use crate::wiring::{handler, with};

const BUTTON_STEP: f64 = 2.0;
// One notch of a wheel is 60 px, two of them show twice as close.
const DOUBLED_PX: f64 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Wheel {
    Closer(f64),
    Along(f64),
}

// Over the tracks the wheel alone scrolls their list.
fn wheel(event: &PointerScrollEvent, over_the_tracks: bool) -> Option<Wheel> {
    let (x, y) = (f64::from(event.delta_x), f64::from(event.delta_y));
    let held = event.modifiers;
    if held.control {
        return (y != 0.0).then(|| Wheel::Closer((y / DOUBLED_PX).exp2()));
    }
    if held.shift || x.abs() > y.abs() {
        return Some(Wheel::Along(if x == 0.0 { -y } else { -x }));
    }
    (!over_the_tracks && y != 0.0).then(|| Wheel::Closer((y / DOUBLED_PX).exp2()))
}

impl PlayerPage {
    pub(super) fn connect_zoom(self: &Rc<Self>, shown: &Shown<'_>) {
        shown.on_zoom_in(handler(self, |page| page.zoom(BUTTON_STEP)));
        shown.on_zoom_out(handler(self, |page| page.zoom(1.0 / BUTTON_STEP)));
        let page = Rc::downgrade(self);
        shown.on_wheel(move |x, width, event, over_the_tracks| {
            let Some(wheel) = wheel(&event, over_the_tracks) else {
                return false;
            };
            let width = f64::from(width.max(1.0));
            with(&page, |page| {
                page.change(|opened| {
                    opened.zoom = match wheel {
                        Wheel::Closer(times) => opened.zoom.closer(times, f64::from(x) / width),
                        Wheel::Along(by) => opened.zoom.scrolled(by / width),
                    };
                });
            });
            true
        });
        let page = Rc::downgrade(self);
        shown.on_show_cut(move |side| {
            with(&page, |page| {
                page.change(|opened| {
                    opened.zoom = opened.zoom.showing(opened.cut.edge(edge_of(side)));
                });
            });
        });
    }

    // Around the playhead when it is in sight, or else around the middle.
    fn zoom(&self, times: f64) {
        self.change(|opened| {
            let (zoom, position) = (opened.zoom, opened.position());
            let share = if zoom.shows(position) {
                zoom.share_of(position)
            } else {
                0.5
            };
            opened.zoom = zoom.closer(times, share);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(x: f32, y: f32, control: bool, shift: bool) -> PointerScrollEvent {
        let mut event = PointerScrollEvent::default();
        (event.delta_x, event.delta_y) = (x, y);
        (event.modifiers.control, event.modifiers.shift) = (control, shift);
        event
    }

    #[test]
    fn the_wheel_zooms_on_the_time_bar_and_scrolls_the_list_over_the_tracks() {
        let notch = turned(0.0, 120.0, false, false);
        assert_eq!(wheel(&notch, false), Some(Wheel::Closer(2.0)));
        assert_eq!(wheel(&notch, true), None);
        for over_the_tracks in [false, true] {
            let held = turned(0.0, -120.0, true, false);
            assert_eq!(wheel(&held, over_the_tracks), Some(Wheel::Closer(0.5)));
        }
    }

    #[test]
    fn shift_or_a_sideways_wheel_moves_along_the_clip() {
        for event in [
            turned(0.0, -60.0, false, true),
            turned(-60.0, 0.0, false, true),
            turned(-60.0, 4.0, false, false),
        ] {
            for over_the_tracks in [false, true] {
                assert_eq!(wheel(&event, over_the_tracks), Some(Wheel::Along(60.0)));
            }
        }
    }

    #[test]
    fn a_wheel_that_does_not_turn_does_nothing() {
        assert_eq!(wheel(&turned(0.0, 0.0, false, false), false), None);
        assert_eq!(wheel(&turned(0.0, 0.0, true, false), true), None);
    }
}

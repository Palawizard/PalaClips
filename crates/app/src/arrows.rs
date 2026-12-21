use palaclips_app_core::view::gallery::Step;
use slint::language::KeyEvent;
use slint::platform::Key;

pub fn arrow(event: &KeyEvent) -> Option<Step> {
    let steps = [
        (Key::LeftArrow, Step::Left),
        (Key::RightArrow, Step::Right),
        (Key::UpArrow, Step::Up),
        (Key::DownArrow, Step::Down),
    ];
    let pressed = |key: Key| event.text == slint::SharedString::from(key);
    let found = steps.into_iter().find(|(key, _)| pressed(*key));
    found.map(|(_, step)| step)
}

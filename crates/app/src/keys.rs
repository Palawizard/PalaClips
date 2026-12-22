use palaclips_app_core::view::steps::Step;
use slint::SharedString;
use slint::language::KeyEvent;
use slint::platform::Key;

pub fn is(event: &KeyEvent, key: Key) -> bool {
    event.text == SharedString::from(key)
}

pub fn arrow(event: &KeyEvent) -> Option<Step> {
    let steps = [
        (Key::LeftArrow, Step::Left),
        (Key::RightArrow, Step::Right),
        (Key::UpArrow, Step::Up),
        (Key::DownArrow, Step::Down),
    ];
    let found = steps.into_iter().find(|(key, _)| is(event, *key));
    found.map(|(_, step)| step)
}

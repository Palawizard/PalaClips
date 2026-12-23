use slint::private_unstable_api::re_exports::{AccessibleRole, AccessibleStringProperty, ItemRc};
use slint::private_unstable_api::re_exports::{ItemWeak, WindowInner};

use super::{CONTROLS, label, read_in};

fn has_a_state(item: &ItemRc) -> bool {
    let checkable = item.accessible_string_property(AccessibleStringProperty::Checkable);
    checkable.is_some_and(|checkable| checkable == "true")
        || item.accessible_role() == AccessibleRole::Tab
}

// What "OwnId" keeps for what has a state: most of the controls that come and go are at a lower index.
const OWN_INDEX: u32 = 2;

pub fn has_its_own_id(control: &ItemRc) -> bool {
    control.index() >= OWN_INDEX || !has_a_state(control)
}

struct Seen {
    item: ItemWeak,
    name: String,
    index: u32,
    has_a_state: bool,
}

impl Seen {
    fn read(window: &WindowInner) -> Vec<Self> {
        let controls = read_in(window).into_iter();
        let controls = controls.filter(|item| CONTROLS.contains(&item.accessible_role()));
        let seen = controls.map(|item| Self {
            item: item.downgrade(),
            name: label(&item),
            index: item.index(),
            has_a_state: has_a_state(&item),
        });
        seen.collect()
    }
}

// Slint gives the id of a destroyed component to a new one, where an item is known by its index: a screen reader takes one for the other.
pub struct LostStates {
    shown: Vec<Seen>,
    lost: Vec<Seen>,
}

impl LostStates {
    pub fn watched_from(window: &WindowInner) -> Self {
        Self {
            shown: Seen::read(window),
            lost: Vec::new(),
        }
    }

    // Each control that may be taken for one that had a state and that went away.
    pub fn inherited(&mut self, window: &WindowInner) -> Vec<String> {
        let before = std::mem::replace(&mut self.shown, Seen::read(window));
        let known: Vec<ItemWeak> = before.iter().map(|seen| seen.item.clone()).collect();
        let gone = |seen: &Seen| seen.has_a_state && seen.item.upgrade().is_none();
        self.lost.extend(before.into_iter().filter(gone));
        let new = self.shown.iter();
        let new = new.filter(|seen| !seen.has_a_state && !known.contains(&seen.item));
        let taken = new.filter_map(|seen| {
            let lost = self.lost.iter().find(|lost| lost.index == seen.index)?;
            Some(format!("{} for {}", seen.name, lost.name))
        });
        taken.collect()
    }
}

#[cfg(test)]
mod tests {
    use slint::ComponentHandle;

    use super::*;
    use crate::testing::draw_without_a_screen;

    slint::slint! {
        #[edition = "1.19"]
        export component Witness inherits Window {
            in property <int> shown;
            if shown == 0: Rectangle {
                accessible-role: tab;
                accessible-label: "tab";
            }
            if shown == 1: Rectangle {
                accessible-role: button;
                accessible-label: "same place";
            }
            if shown == 2: Rectangle {
                Rectangle {
                    accessible-role: button;
                    accessible-label: "another place";
                }
            }
            if shown == 3: Rectangle {
                accessible-role: tab;
                accessible-label: "state of its own";
            }
        }
    }

    #[test]
    fn a_control_taken_for_one_that_had_a_state_is_found_and_the_others_are_not() {
        let screen = draw_without_a_screen();
        let witness = Witness::new().expect("witness");
        witness.show().expect("show");
        screen.pass(1);
        let window = WindowInner::from_pub(witness.window());
        let mut found = Vec::new();
        for shown in [1, 2, 3] {
            witness.set_shown(0);
            screen.pass(1);
            let mut states = LostStates::watched_from(window);
            assert!(!has_its_own_id(&read_in(window)[0]), "a tab placed first");
            witness.set_shown(shown);
            screen.pass(1);
            found.push(states.inherited(window));
        }
        assert_eq!(
            found,
            [vec!["same place for tab".to_owned()], vec![], vec![]]
        );
    }

    #[test]
    fn only_a_control_with_a_state_needs_an_id_of_its_own() {
        let screen = draw_without_a_screen();
        let witness = Witness::new().expect("witness");
        witness.show().expect("show");
        witness.set_shown(1);
        screen.pass(1);
        let window = WindowInner::from_pub(witness.window());
        assert!(has_its_own_id(&read_in(window)[0]));
    }
}

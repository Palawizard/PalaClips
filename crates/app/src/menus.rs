use std::borrow::Borrow;
use std::cell::RefCell;

use palaclips_app_core::view::choices::Offer;
use palaclips_app_core::view::menu::{
    CardAction, CardMenuRow, MenuEntry, next_row, row_starting_with,
};
use slint::{Global, Model, ModelRc};

use crate::rows::Rows;
use crate::ui::{MainWindow, MenuIcon, MenuRow, Menus};

pub fn connect(ui: &MainWindow) {
    let menus = Menus::get(ui);
    menus.on_next(|rows, current, step| found(&rows, |rows| next_row(rows, current, step)));
    menus.on_find(|rows, current, typed| {
        found(&rows, |rows| row_starting_with(rows, current, &typed))
    });
}

fn found(rows: &ModelRc<MenuRow>, find: impl Fn(&[MenuEntry<'_>]) -> Option<usize>) -> i32 {
    let rows: Vec<MenuRow> = rows.iter().collect();
    let entries: Vec<MenuEntry<'_>> = rows
        .iter()
        .map(|row| MenuEntry {
            text: &row.text,
            disabled: row.disabled,
        })
        .collect();
    find(&entries).map_or(-1, |index| index as i32)
}

pub fn rows_of<T>(offers: &[Offer<T>]) -> Vec<MenuRow> {
    let rows = offers.iter().map(|offer| MenuRow {
        text: offer.text.as_str().into(),
        disabled: offer.disabled,
        ..MenuRow::default()
    });
    rows.collect()
}

pub fn card_row(row: CardMenuRow) -> MenuRow {
    MenuRow {
        text: row.text.into(),
        keys: row.keys.into(),
        icon: match row.action {
            CardAction::Open => MenuIcon::Open,
            CardAction::Favorite => MenuIcon::Star,
            CardAction::Rename => MenuIcon::Pencil,
            CardAction::Copy => MenuIcon::Copy,
            CardAction::CopyForDiscord => MenuIcon::CopyForDiscord,
            CardAction::Compress => MenuIcon::Shrink,
            CardAction::Join => MenuIcon::Join,
            CardAction::Reveal => MenuIcon::Folder,
            CardAction::Select => MenuIcon::Select,
            CardAction::Trash => MenuIcon::Trash,
        },
        disabled: false,
    }
}

// A list of answers: what is picked is what was shown at that place.
pub struct Choices<T> {
    values: RefCell<Vec<T>>,
    rows: Rows<MenuRow>,
}

impl<T> Default for Choices<T> {
    fn default() -> Self {
        Self {
            values: RefCell::default(),
            rows: Rows::default(),
        }
    }
}

impl<T: Clone> Choices<T> {
    pub fn model(&self) -> ModelRc<MenuRow> {
        self.rows.model()
    }

    pub fn offer(&self, offers: Vec<Offer<T>>) {
        self.rows.replace(rows_of(&offers));
        *self.values.borrow_mut() = offers.into_iter().map(|offer| offer.value).collect();
    }

    pub fn at(&self, index: i32) -> Option<T> {
        let index = usize::try_from(index).ok()?;
        self.values.borrow().get(index).cloned()
    }

    pub fn place<Q: PartialEq + ?Sized>(&self, wanted: &Q) -> i32
    where
        T: Borrow<Q>,
    {
        let values = self.values.borrow();
        let found = values.iter().position(|value| value.borrow() == wanted);
        found.map_or(-1, |index| index as i32)
    }
}

pub fn shortcuts(rows: Vec<(String, String)>) -> Vec<MenuRow> {
    let rows = rows.into_iter().map(|(keys, text)| MenuRow {
        text: text.into(),
        keys: keys.into(),
        ..MenuRow::default()
    });
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_found_by_its_place_and_the_place_by_its_answer() {
        let choices = Choices::default();
        assert_eq!((choices.at(0), choices.place(&30)), (None, -1));
        let disabled = Offer {
            disabled: true,
            ..Offer::new(60, "1 min".into())
        };
        choices.offer(vec![Offer::new(30, "30 s".into()), disabled]);
        assert_eq!((choices.at(1), choices.place(&60)), (Some(60), 1));
        assert_eq!((choices.at(-1), choices.at(2)), (None, None));
        let rows: Vec<_> = choices.model().iter().collect();
        assert_eq!(rows[0].text, "30 s");
        assert_eq!((rows[0].disabled, rows[1].disabled), (false, true));
    }
}

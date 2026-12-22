use palaclips_app_core::view::menu::{MenuEntry, next_row, row_starting_with};
use slint::{Global, Model, ModelRc};

use crate::ui::{MainWindow, MenuRow, Menus};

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

pub fn choices(texts: impl IntoIterator<Item = String>) -> Vec<MenuRow> {
    let rows = texts.into_iter().map(|text| MenuRow {
        text: text.into(),
        ..MenuRow::default()
    });
    rows.collect()
}

pub fn shortcuts(rows: Vec<(String, String)>) -> Vec<MenuRow> {
    let rows = rows.into_iter().map(|(keys, text)| MenuRow {
        text: text.into(),
        keys: keys.into(),
        ..MenuRow::default()
    });
    rows.collect()
}

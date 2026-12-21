use palaclips_app_core::view::menu::{MenuEntry, next_row, row_starting_with};
use slint::{ComponentHandle, Global, Model};

use crate::ui::{MainWindow, MenuRow, Menus};

pub fn connect(ui: &MainWindow) {
    let menus = Menus::get(ui);
    let window = ui.as_weak();
    menus.on_next(move |current, step| {
        window
            .upgrade()
            .map_or(-1, |ui| found(&ui, |rows| next_row(rows, current, step)))
    });
    let window = ui.as_weak();
    menus.on_find(move |current, typed| {
        window.upgrade().map_or(-1, |ui| {
            found(&ui, |rows| row_starting_with(rows, current, &typed))
        })
    });
}

fn found(ui: &MainWindow, find: impl Fn(&[MenuEntry<'_>]) -> Option<usize>) -> i32 {
    let rows: Vec<MenuRow> = Menus::get(ui).get_rows().iter().collect();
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

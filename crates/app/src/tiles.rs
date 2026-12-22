use std::rc::Rc;

use palaclips_app_core::view::tracks::{TrackColor, app_order, kind_of_title, track_color};
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::TrackKind;
use slint::{ModelRc, VecModel};

use crate::ui::TrackIcon;

pub const FIRST_APPLICATION_COLOR: i32 = 3;

pub fn icon_of(kind: TrackKind) -> TrackIcon {
    match kind {
        TrackKind::Mix => TrackIcon::Mix,
        TrackKind::Microphone => TrackIcon::Microphone,
        TrackKind::Game => TrackIcon::Game,
        TrackKind::Application => TrackIcon::Application,
    }
}

pub fn color_index(color: TrackColor) -> i32 {
    match color {
        TrackColor::Mix => 0,
        TrackColor::Microphone => 1,
        TrackColor::Game => 2,
        TrackColor::Application(slot) => FIRST_APPLICATION_COLOR + slot as i32,
    }
}

pub fn track_colors(titles: &[String], audio: &AudioSettings) -> ModelRc<i32> {
    let order = app_order(audio);
    let colors = titles.iter().map(|title| {
        let kind = kind_of_title(title, Some(audio));
        color_index(track_color(kind, title, &order))
    });
    ModelRc::from(Rc::new(VecModel::from(colors.collect::<Vec<_>>())))
}

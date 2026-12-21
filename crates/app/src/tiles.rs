use std::path::Path;
use std::rc::Rc;

use palaclips_app_core::view::tracks::{TrackColor, app_order, kind_of_title, track_color};
use palaclips_engine::config::AudioSettings;
use slint::{Image, ModelRc, VecModel};

use crate::icons::Pixels;

pub const FIRST_APPLICATION_COLOR: i32 = 3;

pub fn thumbnail(path: Option<&str>) -> Option<Pixels> {
    let path = path?;
    let read = std::fs::read(Path::new(path)).map_err(|error| error.to_string());
    let image = read.and_then(|bytes| {
        Image::load_from_data(&bytes, Some("jpg")).map_err(|error| error.to_string())
    });
    match image {
        Ok(image) => image.to_rgba8(),
        Err(error) => {
            tracing::warn!(%error, path, "vignette illisible");
            None
        }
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

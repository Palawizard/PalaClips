pub const MIN_VIDEO_HEIGHT: f32 = 112.0;
pub const LANE_HEIGHT: f32 = 53.0;
pub const MIN_TRACKS_HEIGHT: f32 = 2.0 * LANE_HEIGHT;
const VIDEO_SHARE: f32 = 0.4;
const VIDEO_SHARE_OF_ROOM: f32 = 0.6;
const OTHER_ROWS: f32 = 380.0;

// `room` is what the picture and the tracks share, `lanes` what all the tracks need and `chosen` what someone gave them.
// What the tracks do not need goes to the picture.
pub fn video_height(window: f32, room: f32, lanes: f32, chosen: Option<u32>) -> f32 {
    let usual = (window * VIDEO_SHARE)
        .min(window - OTHER_ROWS)
        .min(room * VIDEO_SHARE_OF_ROOM);
    let tracks = chosen.map_or(room - usual, |tracks| tracks as f32);
    let tracks = tracks.max(MIN_TRACKS_HEIGHT).min(lanes);
    (room - tracks).max(MIN_VIDEO_HEIGHT).round()
}

pub fn tracks_height(room: f32, video: f32) -> u32 {
    let video = video.min(room - MIN_TRACKS_HEIGHT).max(MIN_VIDEO_HEIGHT);
    (room - video).max(MIN_TRACKS_HEIGHT).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANY: f32 = 2000.0;

    #[test]
    fn the_video_takes_two_fifths_of_a_window_nobody_changed() {
        assert_eq!(video_height(1000.0, 700.0, MANY, None), 400.0);
        assert_eq!(video_height(600.0, 400.0, MANY, None), 220.0);
        assert_eq!(video_height(480.0, 250.0, MANY, None), MIN_VIDEO_HEIGHT);
    }

    #[test]
    fn what_the_tracks_do_not_need_goes_to_the_video() {
        assert_eq!(video_height(1000.0, 700.0, 212.0, None), 488.0);
        assert_eq!(video_height(1000.0, 700.0, 53.0, None), 647.0);
        assert_eq!(video_height(1000.0, 700.0, 53.0, Some(400)), 647.0);
        assert_eq!(video_height(1000.0, 700.0, 0.0, Some(400)), 700.0);
    }

    #[test]
    fn an_open_export_panel_leaves_two_tracks_in_view() {
        assert_eq!(video_height(760.0, 437.0, MANY, None), 262.0);
        assert_eq!(video_height(600.0, 256.0, MANY, None), 150.0);
        assert_eq!(tracks_height(256.0, 150.0), 106);
    }

    #[test]
    fn a_chosen_height_of_the_tracks_gives_the_rest_to_the_video() {
        assert_eq!(video_height(760.0, 500.0, MANY, Some(120)), 380.0);
        assert_eq!(video_height(1000.0, 740.0, MANY, Some(120)), 620.0);
    }

    #[test]
    fn neither_the_video_nor_the_tracks_disappear() {
        assert_eq!(video_height(760.0, 500.0, MANY, Some(0)), 394.0);
        assert_eq!(
            video_height(760.0, 500.0, MANY, Some(900)),
            MIN_VIDEO_HEIGHT
        );
        assert_eq!(tracks_height(500.0, 900.0), 106);
        assert_eq!(tracks_height(500.0, 0.0), 388);
        assert_eq!(tracks_height(100.0, 300.0), 106);
    }

    #[test]
    fn a_dragged_height_comes_back_the_same() {
        let tracks = tracks_height(500.0, 317.0);
        assert_eq!(video_height(760.0, 500.0, MANY, Some(tracks)), 317.0);
    }
}

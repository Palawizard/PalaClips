use palaclips_app_core::view::zoom::Zoom;
use palaclips_engine::library::PEAKS_PER_SEC;
use slint::{Image, Rgba8Pixel};

use crate::icons::Pixels;

pub const HEIGHT: f32 = 36.0;
const LOUDEST: f32 = 255.0;
const THINNEST: f32 = 0.5;
// A time computed just below a peak still means that peak.
const SAME_PEAK: f64 = 1e-6;

// Only the shape is drawn: the page gives it the color of the track in the current theme.
pub fn picture(peaks: &[u8], zoom: Zoom, width: f32, scale: f32) -> Image {
    let (width, height) = (size(width * scale), size(HEIGHT * scale));
    let mut pixels = Pixels::new(width, height);
    let middle = height as f32 / 2.0;
    let halves: Vec<f32> = (0..width)
        .map(|x| (loudest(peaks, zoom, x, width) / LOUDEST * middle).max(THINNEST * scale))
        .collect();
    let rows = pixels.make_mut_slice().chunks_exact_mut(width as usize);
    for (y, row) in rows.enumerate() {
        let away = (y as f32 + 0.5 - middle).abs();
        for (pixel, half) in row.iter_mut().zip(&halves) {
            let covered = (half - away + 0.5).clamp(0.0, 1.0);
            *pixel = Rgba8Pixel::new(255, 255, 255, (covered * 255.0).round() as u8);
        }
    }
    Image::from_rgba8(pixels)
}

fn size(length: f32) -> u32 {
    length.round().max(1.0) as u32
}

fn loudest(peaks: &[u8], zoom: Zoom, x: u32, width: u32) -> f32 {
    let seconds = |x: u32| zoom.seconds_at(f64::from(x) / f64::from(width));
    let at = |x: u32| (seconds(x) * PEAKS_PER_SEC as f64 + SAME_PEAK) as usize;
    let from = at(x);
    let to = at(x + 1).max(from + 1).min(peaks.len());
    let peak = peaks.get(from..to).unwrap_or_default().iter().max();
    peak.copied().unwrap_or_default().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(peaks: &[u8]) -> Zoom {
        Zoom::whole(peaks.len() as f64 / PEAKS_PER_SEC as f64)
    }

    fn heights(peaks: &[u8], width: f32, scale: f32) -> Vec<usize> {
        heights_in(peaks, whole(peaks), width, scale)
    }

    fn heights_in(peaks: &[u8], zoom: Zoom, width: f32, scale: f32) -> Vec<usize> {
        let picture = picture(peaks, zoom, width, scale);
        let pixels = picture.to_rgba8().expect("pixels");
        let (width, slice) = (pixels.width() as usize, pixels.as_slice());
        let filled = |x: usize| {
            let column = slice.iter().skip(x).step_by(width);
            column.filter(|pixel| pixel.a > 127).count()
        };
        (0..width).map(filled).collect()
    }

    #[test]
    fn a_wave_is_as_high_as_its_sound_at_each_place() {
        assert_eq!(heights(&[255, 128, 0], 3.0, 1.0), [36, 18, 2]);
    }

    #[test]
    fn a_short_loud_sound_is_not_lost_in_a_narrow_wave() {
        let mut peaks = vec![0; 1600];
        peaks[1101] = 255;
        let heights = heights(&peaks, 200.0, 1.0);
        assert_eq!(heights.iter().filter(|height| **height == 36).count(), 1);
    }

    #[test]
    fn a_wave_keeps_the_size_of_its_lane_on_a_dense_screen() {
        let image = picture(&[10; 40], whole(&[10; 40]), 100.0, 1.5);
        assert_eq!((image.size().width, image.size().height), (150, 54));
    }

    #[test]
    fn a_closer_wave_shows_only_its_part_of_the_sound() {
        let mut peaks = vec![0; 10 * PEAKS_PER_SEC];
        peaks[5 * PEAKS_PER_SEC..6 * PEAKS_PER_SEC].fill(255);
        let zoom = Zoom::whole(10.0).closer(5.0, 0.5);
        assert_eq!((zoom.from(), zoom.span()), (4.0, 2.0));
        let heights = heights_in(&peaks, zoom, 200.0, 1.0);
        assert!(heights[..100].iter().all(|height| *height <= 2));
        assert!(heights[100..].iter().all(|height| *height == 36));
    }

    #[test]
    fn a_track_shorter_than_the_clip_ends_before_it() {
        let heights = heights_in(&[255; PEAKS_PER_SEC], Zoom::whole(2.0), 100.0, 1.0);
        assert!(heights[..50].iter().all(|height| *height == 36));
        assert!(heights[50..].iter().all(|height| *height <= 2));
    }

    #[test]
    fn a_track_without_peaks_is_a_thin_line() {
        assert!(heights(&[], 4.0, 1.0).iter().all(|height| *height <= 2));
    }
}

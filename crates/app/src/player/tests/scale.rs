use std::ops::RangeInclusive;

use palaclips_engine::library::PEAKS_PER_SEC;
use slint::Rgb8Pixel;
use slint::private_unstable_api::re_exports::ItemRc;

use super::super::state::Wave;
use super::*;

pub const SIZES: [(u32, u32); 3] = [(900, 600), (1180, 760), (1920, 1080)];
const TIME_BAR: f32 = 40.0;

impl OnScreen {
    // Silent waves: nothing but the playhead is drawn away from their middle.
    pub fn draw_silence(&self) {
        self.player().change(|opened| {
            for wave in &mut opened.waves {
                let peaks = vec![0; 64];
                let picture = self.player().picture(&peaks, opened.zoom);
                *wave = Wave::Read { peaks, picture };
            }
        });
        self.settle();
    }

    pub fn time_bar(&self) -> ItemRc {
        self.item(AccessibleRole::Slider, "Position de lecture")
    }

    fn row(&self, pixels: &[Rgb8Pixel], width: u32, y: f32) -> Vec<Rgb8Pixel> {
        let from = y as usize * width as usize;
        pixels[from..from + width as usize].to_vec()
    }
}

fn middle_of(row: &[Rgb8Pixel], shown: &RangeInclusive<f32>, ink: Rgb8Pixel) -> Option<f32> {
    let inked = |(x, pixel): (usize, &Rgb8Pixel)| (*pixel == ink).then_some(x as f32);
    let columns = row.iter().enumerate().filter_map(inked);
    let columns: Vec<f32> = columns.filter(|x| shown.contains(x)).collect();
    let (first, last) = (columns.first()?, columns.last()?);
    assert!(
        last - first <= 2.0,
        "one line and nothing else: {columns:?}"
    );
    Some((first + last) / 2.0)
}

#[test]
fn a_moment_is_at_the_same_place_on_the_time_bar_and_on_the_waves() {
    let app = TestApp::new("player-scale");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let scheme = slint::language::ColorScheme::Dark;
    crate::ui::Palette::get(opened.page.ui()).set_color_scheme(scheme);
    let whole = Zoom::whole(LENGTH);
    for size in SIZES {
        opened.resize(size.0, size.1);
        for zoom in [whole, whole.closer(7.0, 0.4), whole.closer(60.0, 0.8)] {
            opened.player().change(|opened| opened.zoom = zoom);
            opened.draw_silence();
            opened.playheads_are_aligned(&player, size, zoom);
        }
    }
}

impl OnScreen {
    fn playheads_are_aligned(&self, player: &FakePlayer, (width, height): (u32, u32), zoom: Zoom) {
        let ink = Rgb8Pixel::new(0xe8, 0xec, 0xf4);
        let time_bar = self.time_bar();
        let (bar, end) = (inside(&time_bar, 0.0, 0.5), inside(&time_bar, 1.0, 0.5));
        let shown = bar.0 - 1.0..=end.0 + 1.0;
        let lane = self.item(AccessibleRole::Groupbox, "Mix complet");
        let wave = inside(&lane, 0.0, 0.5).1 - 14.0;
        for share in [0.01, 0.2, 0.5, 0.79, 0.99] {
            player.reaches(zoom.seconds_at(share));
            self.player().draw();
            let pixels = self.screen.after(1);
            let row = self.row(&pixels, width, bar.1 - TIME_BAR / 2.0 + 5.0);
            let on_the_bar = middle_of(&row, &shown, ink).expect("playhead of the bar");
            let row = self.row(&pixels, width, wave);
            let on_the_wave = middle_of(&row, &shown, ink).expect("playhead of the wave");
            let expected = bar.0 + share as f32 * (end.0 - bar.0);
            let what = format!("{width}x{height}, {zoom:?}, {share}");
            assert!(
                (on_the_bar - on_the_wave).abs() <= 1.0,
                "{what}: {on_the_bar} and {on_the_wave}"
            );
            assert!(
                (on_the_bar - expected).abs() <= 1.5,
                "{what}: {on_the_bar} instead of {expected}"
            );
        }
    }
}

impl OnScreen {
    // The waves are read once: moving the view has to draw them again.
    fn draw_one_sound(&self, seconds: f64) {
        let mut peaks = vec![0; LENGTH as usize * PEAKS_PER_SEC];
        peaks[(seconds * PEAKS_PER_SEC as f64) as usize] = 255;
        self.player().change(|opened| {
            for wave in &mut opened.waves {
                let peaks = peaks.clone();
                let picture = self.player().picture(&peaks, opened.zoom);
                *wave = Wave::Read { peaks, picture };
            }
        });
        self.settle();
    }

    fn sound_is_at_its_place(&self, seconds: f64, (width, height): (u32, u32)) {
        let time_bar = self.time_bar();
        let (bar, end) = (inside(&time_bar, 0.0, 0.5), inside(&time_bar, 1.0, 0.5));
        let lane = self.item(AccessibleRole::Groupbox, "Mix complet");
        let row = self.row(
            &self.screen.after(1),
            width,
            inside(&lane, 0.0, 0.5).1 - 14.0,
        );
        let opened = self.player().opened.borrow();
        let zoom = opened.as_ref().expect("clip").zoom;
        let from = bar.0 + zoom.share_of(seconds) as f32 * (end.0 - bar.0);
        let to = zoom.share_of(seconds + 1.0 / PEAKS_PER_SEC as f64);
        let to = bar.0 + to as f32 * (end.0 - bar.0);
        let playhead = bar.0
            + zoom.share_of(opened.as_ref().expect("clip").position()) as f32 * (end.0 - bar.0);
        let nothing = row[playhead as usize + 8];
        let inked = |(x, pixel): (usize, &Rgb8Pixel)| (*pixel != nothing).then_some(x as f32);
        let columns = row.iter().enumerate().filter_map(inked);
        let shown = bar.0 + 1.0..=end.0 - 1.0;
        let columns: Vec<f32> = columns
            .filter(|x| shown.contains(x) && (x - playhead).abs() > 3.0)
            .collect();
        let what = format!("{width}x{height}, {zoom:?}: {columns:?} for {from}..{to}");
        assert!(!columns.is_empty(), "{what}");
        assert!((columns[0] - from).abs() <= 1.5, "{what}");
        assert!((columns[columns.len() - 1] - to).abs() <= 1.5, "{what}");
    }
}

#[test]
fn a_sound_stays_at_its_place_when_the_view_gets_closer_then_moves() {
    let app = TestApp::new("player-scale-sound");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let scheme = slint::language::ColorScheme::Dark;
    crate::ui::Palette::get(opened.page.ui()).set_color_scheme(scheme);
    let sound = 32.0;
    for size in SIZES {
        opened.resize(size.0, size.1);
        opened
            .player()
            .change(|opened| opened.zoom = Zoom::whole(LENGTH));
        player.reaches(20.0);
        opened.draw_one_sound(sound);
        opened.sound_is_at_its_place(sound, size);
        opened.click_on(AccessibleRole::Button, "Zoom avant");
        opened.settle();
        opened.sound_is_at_its_place(sound, size);
        opened.click_on(AccessibleRole::Button, "Zoom avant");
        opened.player_shown().invoke_toggle();
        let before = opened.zoom().from();
        player.reaches(33.0);
        opened.player().tick();
        opened.settle();
        assert_ne!(
            opened.zoom().from(),
            before,
            "the view followed the playhead"
        );
        opened.sound_is_at_its_place(sound, size);
        opened.player_shown().invoke_toggle();
    }
}

use super::*;
use crate::testing::label;

impl Opened {
    fn numbers(&self) -> Vec<String> {
        self.items(AccessibleRole::Spinbox)
            .iter()
            .map(label)
            .collect()
    }

    fn tuned(&self) -> Vec<String> {
        let tracks = self.audio_shown().get_tracks();
        tracks.iter().map(|track| track.tuned.into()).collect()
    }
}

#[test]
fn the_offset_and_the_gain_wait_behind_the_button_of_their_track() {
    let app = with_engine("audio-folded", &["Discord"]);
    let opened = Opened::on_audio(&app, &[]);
    assert_eq!(opened.numbers(), Vec::<String>::new());
    assert_eq!(opened.tuned(), [""; 4]);
    opened.unfold_the_microphone();
    assert_eq!(
        opened.numbers(),
        [
            "Décalage de Micro en millisecondes",
            "Gain du micro en décibels"
        ]
    );
    opened.press(Key::Return);
    assert_eq!(opened.numbers(), Vec::<String>::new());
    opened.unfold_the_track("Discord");
    assert_eq!(opened.numbers(), ["Décalage de Discord en millisecondes"]);
}

#[test]
fn a_changed_offset_or_gain_is_read_without_opening_the_track() {
    let app = with_engine("audio-tuned", &["Discord"]);
    app.core
        .update(|settings| {
            let audio = &mut settings.engine.audio;
            audio.microphone_sync_offset_ms = -420;
            audio.microphone_gain_db = 3.0;
            audio.app_tracks[0].sync_offset_ms = 12;
        })
        .expect("tuned");
    let opened = Opened::on_audio(&app, &[]);
    let microphone = "Décalage : \u{2212}420 ms · Gain : +3 dB";
    assert_eq!(opened.tuned(), ["", microphone, "Décalage : +12 ms", ""]);
    let line = opened.track("microphone").label;
    assert!(line.contains("\u{2212}420 ms, Gain : +3 dB"), "{line}");
    opened.unfold_the_microphone();
    assert_eq!(opened.tuned()[1], "", "its fields say it");
}

#[test]
fn every_field_of_the_unfolded_tracks_is_reached_in_a_small_window() {
    let app = recording("audio-unfolded", &["Discord", "Spotify"]);
    let opened = Opened::on_audio(&app, &[session("Firefox", 0.4)]);
    opened.resize(900, 600);
    let folded = opened.reach_every_control();
    let tracks = opened.audio_shown().get_tracks();
    let keys: Vec<_> = tracks.iter().map(|track| track.key).collect();
    for key in keys {
        opened.audio_shown().invoke_tune(key);
    }
    opened.settle();
    opened.press(Key::Home);
    assert_eq!(opened.reach_every_control(), folded + 6);
    opened.assert_every_language_fits(&app);
}

#[test]
fn the_advice_on_virtual_devices_is_for_those_who_run_one() {
    let app = recording("audio-virtual-chain", &[]);
    let opened = Opened::on_audio(&app, &[]);
    let shown = Calibration::get(opened.page.ui());
    let panel = &opened.page.audio().calibration;
    assert!(!shown.get_with_virtual_chain());
    let running = vec!["explorer.exe".into(), "voicemeeter8x64.exe".into()];
    panel.programs_listed(opened.page.ui(), Ok(running));
    assert!(shown.get_with_virtual_chain());
    panel.programs_listed(opened.page.ui(), Ok(vec!["explorer.exe".into()]));
    assert!(!shown.get_with_virtual_chain());
}

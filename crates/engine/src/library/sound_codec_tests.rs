use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::compress::tests::svt;
use super::export::ExportRequest;
use super::streams::Streams;
use super::*;
use rsmpeg::ffi;

use crate::audio::SAMPLE_RATE;
use crate::config::AudioCodec;
use crate::decode::open_input;
use crate::error::Result;
use crate::player::reader::{Item, Reader};

const STARTS: [f64; 2] = [2.0, 2.5];

// A tone that starts at a known time, another one for each track.
fn tone(track: usize, secs: f64) -> f32 {
    if secs < STARTS[track] {
        return 0.0;
    }
    ((secs * 440.0 * std::f64::consts::TAU).sin() * 0.5) as f32
}

fn source(dir: &Path, codec: AudioCodec, container: Container) -> PathBuf {
    let path = dir.join("source.mp4");
    let source = Source {
        level: tone,
        container,
        codec,
        ..Source::lasting(4)
    };
    source.write(&path);
    path
}

fn heard_from(path: &Path) -> Result<Vec<f64>> {
    let mut reader = Reader::open(path)?;
    let mut starts = vec![f64::NAN; reader.readable_tracks().len()];
    loop {
        match reader.read()? {
            Item::Image(_) => {}
            Item::Sound {
                track,
                first,
                samples,
            } if starts[track].is_nan() => {
                if let Some(at) = samples.iter().position(|sample| sample.abs() > 0.1) {
                    starts[track] = (first + at as i64 / 2) as f64 / f64::from(SAMPLE_RATE);
                }
            }
            Item::Sound { .. } => {}
            Item::End { .. } => return Ok(starts),
        }
    }
}

fn starts_at(path: &Path, expected: &[f64]) {
    let heard = heard_from(path).expect("readable");
    assert_eq!(heard.len(), expected.len(), "{heard:?}");
    let on_time = |(heard, expected): (&f64, &f64)| (heard - expected).abs() < 0.01;
    assert!(heard.iter().zip(expected).all(on_time), "{heard:?}");
}

fn codecs(path: &Path) -> Vec<ffi::AVCodecID> {
    let input = open_input(path).expect("input");
    let sounds = Streams::of(&input).sounds;
    sounds
        .iter()
        .map(|sound| sound.parameters.codec_id)
        .collect()
}

fn cut(source: &Path, name: &str, mix: bool) -> Result<PathBuf> {
    let request = ExportRequest {
        source: source.to_owned(),
        output: source.with_file_name(name),
        start_secs: 1.0,
        end_secs: 4.0,
        precise: false,
        tracks: vec![0, 1],
        gains: Vec::new(),
        mix,
        mix_title: "Mix".into(),
        mix_kbps: 192,
    };
    let losses = export_clip(&request, &[], &mut |_| {}, &AtomicBool::new(false))?;
    assert_eq!(losses, Losses::default());
    Ok(request.output)
}

#[test]
fn every_sound_is_heard_on_time_in_either_codec() {
    let written = [
        (AudioCodec::Aac, Container::Usual),
        (AudioCodec::Opus, Container::Usual),
        (AudioCodec::Opus, Container::Recorded),
        (AudioCodec::Opus, Container::Unfinished),
    ];
    for (codec, container) in written {
        let dir = scratch("sound-codec", codec.label());
        starts_at(&source(&dir, codec, container), &STARTS);
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn a_cut_keeps_an_opus_sound_as_it_is_and_on_time() -> Result<()> {
    let dir = scratch("sound-codec", "cut");
    let source = source(&dir, AudioCodec::Opus, Container::Usual);
    let cut = cut(&source, "cut.mp4", false)?;
    starts_at(&cut, &[1.0, 1.5]);
    assert_eq!(codecs(&cut), [ffi::AV_CODEC_ID_OPUS; 2]);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_mix_of_opus_sounds_is_in_aac_and_on_time() -> Result<()> {
    let dir = scratch("sound-codec", "mix");
    let source = source(&dir, AudioCodec::Opus, Container::Usual);
    let mixed = cut(&source, "mix.mp4", true)?;
    starts_at(&mixed, &[1.0]);
    assert_eq!(codecs(&mixed), [ffi::AV_CODEC_ID_AAC]);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

#[test]
fn a_compressed_opus_clip_keeps_its_tracks_on_time() -> Result<()> {
    let dir = scratch("sound-codec", "compress");
    let source = source(&dir, AudioCodec::Opus, Container::Usual);
    let (codec, target_bytes) = (CompressCodec::Av1, 400_000);
    let plan = plan_compression(
        &probe_source(&source)?,
        target_bytes,
        codec,
        true,
        None,
        3.0,
    )?;
    let request = CompressRequest {
        output: dir.join("small.mp4"),
        source,
        target_bytes,
        codec,
        all_tracks: true,
        audio: None,
        start_secs: 1.0,
        end_secs: Some(4.0),
        plan,
    };
    compress(&request, &svt(), &mut |_| {}, &AtomicBool::new(false))?;
    starts_at(&request.output, &[1.0, 1.5]);
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}

use std::time::Duration;

use anyhow::{Result, anyhow, ensure};
use palaclips_engine::clock::{HNS_PER_SECOND, Hns};
use serde_json::{Value, json};
use wasapi::{
    AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat, initialize_mta,
};

const RATE: u32 = 48_000;
const CHANNELS: usize = 2;
const BURST_FRAMES: u64 = 960;
const HALF_PERIOD: u64 = 24;
const WAIT_MS: u32 = 200;
const MOST_SPREAD_MS: f64 = 5.0;

struct Burst {
    written: Hns,
    heard: Hns,
}

pub fn probe_loopback(seconds: u32, buffer_ms: i64, amplitude: f32) -> Result<()> {
    let deadline = Hns::now() + Hns(i64::from(seconds + 1) * HNS_PER_SECOND);
    let listener = std::thread::spawn(move || listen(deadline, amplitude / 2.0));
    std::thread::sleep(Duration::from_millis(300));
    let bursts = emit(deadline - Hns::from_millis(300), buffer_ms, amplitude)?;
    let captured = listener
        .join()
        .map_err(|_| anyhow!("fil de capture arrêté"))??;
    let delays = delays(&bursts, &captured)?;
    println!(
        "{}",
        json!({
            "signals": delays.len(),
            "after_output_clock_ms": summary(delays.iter().map(|delay| delay.0)),
            "after_write_ms": summary(delays.iter().map(|delay| delay.1)),
        })
    );
    Ok(())
}

fn delays(bursts: &[Burst], captured: &[Hns]) -> Result<Vec<(f64, f64)>> {
    let delays: Vec<(f64, f64)> = bursts
        .iter()
        .filter_map(|burst| {
            let at = captured
                .iter()
                .min_by_key(|at| (**at - burst.heard).0.abs())
                .filter(|at| (**at - burst.heard).0.abs() < HNS_PER_SECOND / 3)?;
            let after = |moment: Hns| (*at - moment).as_secs_f64() * 1e3;
            Some((after(burst.heard), after(burst.written)))
        })
        .collect();
    ensure!(
        !delays.is_empty() && delays.len() == bursts.len(),
        "{} signaux retrouvés dans le loopback sur {} émis",
        delays.len(),
        bursts.len()
    );
    let spread = spread(delays.iter().map(|delay| delay.0));
    ensure!(
        spread <= MOST_SPREAD_MS,
        "retard instable : {spread:.1} ms entre le plus court et le plus long"
    );
    Ok(delays)
}

fn spread(delays: impl Iterator<Item = f64> + Clone) -> f64 {
    delays.clone().fold(f64::NEG_INFINITY, f64::max) - delays.fold(f64::INFINITY, f64::min)
}

fn summary(delays: impl ExactSizeIterator<Item = f64> + Clone) -> Value {
    let count = delays.len() as f64;
    let rounded = |value: f64| (value * 100.0).round() / 100.0;
    json!({
        "min": rounded(delays.clone().fold(f64::INFINITY, f64::min)),
        "mean": rounded(delays.clone().sum::<f64>() / count),
        "max": rounded(delays.fold(f64::NEG_INFINITY, f64::max)),
    })
}

fn open(direction: Direction, buffer: Hns) -> Result<AudioClient> {
    initialize_mta()
        .ok()
        .map_err(|error| anyhow!("COM : {error}"))?;
    let device = DeviceEnumerator::new()?.get_default_device(&Direction::Render)?;
    let mut client = device.get_iaudioclient()?;
    client.initialize_client(
        &WaveFormat::new(32, 32, &SampleType::Float, RATE as usize, CHANNELS, None),
        &direction,
        &StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: buffer.0,
        },
    )?;
    Ok(client)
}

fn emit(deadline: Hns, buffer_ms: i64, amplitude: f32) -> Result<Vec<Burst>> {
    let client = open(Direction::Render, Hns::from_millis(buffer_ms))?;
    let event = client.set_get_eventhandle()?;
    let render = client.get_audiorenderclient()?;
    let clock = client.get_audioclock()?;
    let frequency = clock.get_frequency()? as f64;
    client.start_stream()?;
    let mut position = 0u64;
    let mut bytes = Vec::new();
    let mut written = Vec::new();
    let mut bursts = Vec::new();
    while Hns::now() < deadline {
        event.wait_for_event(WAIT_MS)?;
        let frames = u64::from(client.get_available_space_in_frames()?);
        bytes.clear();
        for frame in position..position + frames {
            let within = frame % u64::from(RATE);
            let sounding = frame >= u64::from(RATE) && within < BURST_FRAMES;
            if sounding && within == 0 {
                written.push((frame, Hns::now()));
            }
            let sample = match (sounding, within / HALF_PERIOD % 2) {
                (false, _) => 0.0,
                (true, 0) => amplitude,
                (true, _) => -amplitude,
            };
            bytes.extend([sample.to_le_bytes(); CHANNELS].concat());
        }
        render.write_to_device(frames as usize, &bytes, None)?;
        position += frames;
        let (played, at) = clock.get_position()?;
        let played = played as f64 / frequency;
        written.retain(|(frame, when)| {
            let start = *frame as f64 / f64::from(RATE);
            if played >= start {
                bursts.push(Burst {
                    written: *when,
                    heard: Hns(at as i64) - Hns::from_secs_f64(played - start),
                });
            }
            played < start
        });
    }
    client.stop_stream()?;
    Ok(bursts)
}

fn listen(deadline: Hns, threshold: f32) -> Result<Vec<Hns>> {
    let client = open(Direction::Capture, Hns::from_millis(100))?;
    let event = client.set_get_eventhandle()?;
    let reader = client.get_audiocaptureclient()?;
    client.start_stream()?;
    let mut buffer = Vec::new();
    let mut starts: Vec<Hns> = Vec::new();
    while Hns::now() < deadline {
        event.wait_for_event(WAIT_MS).ok();
        while let Some(frames) = reader.get_next_packet_size()?.filter(|frames| *frames > 0) {
            buffer.resize(frames as usize * CHANNELS * 4, 0);
            let (read, info) = reader.read_from_device(&mut buffer)?;
            let loud = buffer[..read as usize * CHANNELS * 4]
                .as_chunks::<8>()
                .0
                .iter()
                .position(|[a, b, c, d, ..]| {
                    f32::from_le_bytes([*a, *b, *c, *d]).abs() > threshold
                });
            let Some(offset) = loud.filter(|_| !info.flags.silent) else {
                continue;
            };
            ensure!(
                !info.flags.timestamp_error,
                "le loopback ne sait pas dater le son"
            );
            let at =
                Hns(info.timestamp as i64) + Hns::from_secs_f64(offset as f64 / f64::from(RATE));
            if starts
                .last()
                .is_none_or(|last| (at - *last).0 > HNS_PER_SECOND / 2)
            {
                starts.push(at);
            }
        }
    }
    client.stop_stream()?;
    Ok(starts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bursts() -> Vec<Burst> {
        (1..=4)
            .map(|second| Burst {
                written: Hns::from_millis(second * 1_000 - 50),
                heard: Hns::from_millis(second * 1_000),
            })
            .collect()
    }

    fn captured(delays: [i64; 4]) -> Vec<Hns> {
        (1..=4)
            .zip(delays)
            .map(|(second, delay)| Hns::from_millis(second * 1_000 + delay))
            .collect()
    }

    #[test]
    fn a_steady_delay_is_measured_from_both_clocks() {
        let delays = delays(&bursts(), &captured([42; 4])).expect("delays");
        assert_eq!(delays.len(), 4);
        for (after_heard, after_written) in delays {
            assert!((after_heard - 42.0).abs() < 1e-6);
            assert!((after_written - 92.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_missing_signal_or_an_unsteady_delay_is_refused() {
        let mut missing = captured([42; 4]);
        missing.remove(2);
        assert!(delays(&bursts(), &missing).is_err());
        assert!(delays(&bursts(), &[]).is_err());
        assert!(delays(&bursts(), &captured([42, 42, 48, 42])).is_err());
        assert!(delays(&bursts(), &captured([42, 42, 46, 42])).is_ok());
    }
}

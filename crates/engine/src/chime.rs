use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SAMPLE_RATE: u32 = 48_000;
const VOLUME: f32 = 0.22;
type Note = (f32, f32, f32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Saved,
    RecordingStarted,
    RecordingStopped,
    ClipFinished,
    Failed,
    ReplayArmed,
}

impl Sound {
    fn notes(self) -> &'static [Note] {
        match self {
            Self::Saved => &[(880.0, 0.0, 0.11), (1318.5, 0.075, 0.2)],
            Self::RecordingStarted => &[(523.25, 0.0, 0.1), (783.99, 0.075, 0.2)],
            Self::RecordingStopped => &[(783.99, 0.0, 0.1), (523.25, 0.075, 0.2)],
            Self::ClipFinished => &[
                (880.0, 0.0, 0.1),
                (1318.5, 0.075, 0.1),
                (1760.0, 0.15, 0.22),
            ],
            Self::Failed => &[
                (311.13, 0.0, 0.13),
                (311.13, 0.16, 0.13),
                (207.65, 0.32, 0.26),
            ],
            Self::ReplayArmed => &[(987.77, 0.0, 0.07), (987.77, 0.1, 0.18)],
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Saved => 0,
            Self::RecordingStarted => 1,
            Self::RecordingStopped => 2,
            Self::ClipFinished => 3,
            Self::Failed => 4,
            Self::ReplayArmed => 5,
        }
    }
}

fn length_secs(notes: &[Note]) -> f32 {
    let ends = notes.iter().map(|(_, start, duration)| start + duration);
    ends.fold(0.0, f32::max)
}

// Windows plays one sound at a time, and a confirmation must not cover the failure just before it.
fn gives_way(sound: Sound, since_a_failure: Option<Duration>) -> bool {
    let failure = Duration::from_secs_f32(length_secs(Sound::Failed.notes()));
    sound != Sound::Failed && since_a_failure.is_some_and(|since| since < failure)
}

fn sound_samples(notes: &[Note]) -> Vec<i16> {
    let count = (length_secs(notes) * SAMPLE_RATE as f32) as usize;
    (0..count)
        .map(|index| {
            let time = index as f32 / SAMPLE_RATE as f32;
            let value: f32 = notes
                .iter()
                .filter(|(_, start, duration)| time >= *start && time < start + duration)
                .map(|(frequency, start, duration)| {
                    let local = time - start;
                    let attack = (local / 0.004).min(1.0);
                    let release = ((duration - local) / 0.03).min(1.0);
                    let decay = (-local * 9.0).exp();
                    (local * frequency * std::f32::consts::TAU).sin() * attack * release * decay
                })
                .sum();
            (value * VOLUME * f32::from(i16::MAX)) as i16
        })
        .collect()
}

fn wav(samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

#[cfg(windows)]
pub fn play(sound: Sound) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    use windows::core::PCWSTR;

    static SOUNDS: [OnceLock<Vec<u8>>; 6] = [const { OnceLock::new() }; 6];
    static LAST_FAILURE: Mutex<Option<Instant>> = Mutex::new(None);
    if let Ok(mut last) = LAST_FAILURE.lock() {
        if gives_way(sound, last.map(|last| last.elapsed())) {
            return;
        }
        if sound == Sound::Failed {
            *last = Some(Instant::now());
        }
    }
    let chime = SOUNDS[sound.index()].get_or_init(|| wav(&sound_samples(sound.notes())));
    // SAFETY: SND_MEMORY reads the WAV from `chime`, a static buffer that outlives the
    // asynchronous playback.
    let played = unsafe {
        PlaySoundW(
            PCWSTR(chime.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if !played.as_bool() {
        tracing::warn!("sound not played");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Sound; 6] = [
        Sound::Saved,
        Sound::RecordingStarted,
        Sound::RecordingStopped,
        Sound::ClipFinished,
        Sound::Failed,
        Sound::ReplayArmed,
    ];

    #[test]
    fn all_sounds_differ() {
        let samples: Vec<_> = ALL.map(|sound| sound_samples(sound.notes())).into();
        for (index, sound) in samples.iter().enumerate() {
            for other in &samples[index + 1..] {
                assert_ne!(sound, other);
            }
        }
        let indices: std::collections::HashSet<_> = ALL.map(Sound::index).into();
        assert_eq!(indices.len(), ALL.len());
    }

    #[test]
    fn a_confirmation_does_not_cover_the_failure_just_before_it() {
        let since = |millis| Some(Duration::from_millis(millis));
        for sound in ALL {
            assert!(!gives_way(sound, None));
            assert!(!gives_way(sound, since(600)));
            assert_eq!(gives_way(sound, since(100)), sound != Sound::Failed);
        }
    }

    #[test]
    fn the_finished_clip_sound_keeps_the_timbre_and_volume_of_the_chime() {
        let peak = |sound: Sound| {
            sound_samples(sound.notes())
                .iter()
                .map(|sample| sample.unsigned_abs())
                .max()
                .unwrap_or(0)
        };
        let saved = f32::from(peak(Sound::Saved));
        let finished = f32::from(peak(Sound::ClipFinished));
        assert!((finished / saved - 1.0).abs() < 0.15, "{saved} {finished}");
        let seconds = sound_samples(Sound::ClipFinished.notes()).len() as f32 / SAMPLE_RATE as f32;
        assert!(seconds < 0.4, "{seconds}");
    }

    #[test]
    fn chime_is_a_short_mono_wav_below_full_scale() {
        let samples = sound_samples(Sound::Saved.notes());
        let seconds = samples.len() as f32 / SAMPLE_RATE as f32;
        assert!((0.2..0.35).contains(&seconds), "{seconds}");
        let peak = samples
            .iter()
            .map(|sample| sample.unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(peak > 1_000 && peak < i16::MAX as u16 / 2, "{peak}");
        let file = wav(&samples);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(file.len(), 44 + samples.len() * 2);
    }
}

use super::reader::{Item, Reader};
use super::state::{Event, Shared, State, frame_at, secs_at};
use crate::decode::seconds;
use crate::error::Result;

const INCOMPLETE_SECS: f64 = 1.0;

pub(super) fn run(shared: &Shared) {
    match open(shared) {
        Ok(reader) => feed(shared, reader),
        Err(error) => shared.fail(error),
    }
}

fn open(shared: &Shared) -> Result<Reader> {
    let reader = Reader::open(shared.clip())?;
    let (duration_secs, readable_tracks) = (reader.duration_secs(), reader.readable_tracks());
    let (video, tracks) = (reader.video().clone(), readable_tracks.len());
    shared.update(|state| state.opened(video, tracks, duration_secs));
    shared.emit(Event::Opened {
        duration_secs,
        readable_tracks,
    });
    Ok(reader)
}

fn feed(shared: &Shared, mut reader: Reader) {
    let end = frame_at(reader.duration_secs());
    let base = reader.video().time_base;
    let mut generation = 0;
    loop {
        let mut state = shared.lock();
        while !state.over() && state.generation == generation && !state.wants_reading() {
            shared.wait(&mut state);
        }
        if state.over() {
            return;
        }
        let target = (state.generation != generation).then_some(state.clock.secs);
        generation = state.generation;
        drop(state);
        let sought = target.map_or(Ok(()), |target| reader.seek(target));
        let read = sought.and_then(|()| reader.read());
        let unreadable_sounds = reader.unreadable_sounds();
        let damaged = reader.take_damaged_tracks();
        deliver(shared, generation, read, |state, item| {
            state.stats.unreadable_sounds = unreadable_sounds;
            store(state, item, end, |ts| frame_at(seconds(ts, base)));
        });
        for track in damaged {
            shared.emit(Event::SoundUnreadable { track });
        }
    }
}

fn deliver(
    shared: &Shared,
    generation: u64,
    read: Result<Item>,
    store: impl FnOnce(&mut State, Item),
) {
    match read {
        Ok(item) => {
            let too_late = shared.update(|state| {
                state.concerns(generation).then(|| store(state, item))?;
                state.voices.newly_missed()
            });
            if let Some(track) = too_late {
                shared.emit(Event::TrackTooLate { track });
            }
        }
        Err(error) => shared.fail_during(generation, error),
    }
}

fn store(state: &mut State, item: Item, end: i64, frame: impl Fn(i64) -> i64) {
    match item {
        Item::Image(packet) => {
            state.voices.reach(frame(packet.dts));
            state.push_packet(packet);
        }
        Item::Sound {
            track,
            first,
            samples,
        } => state.voices.push(track, first, &samples),
        Item::End { reached_secs } => {
            let announced_secs = secs_at(end);
            let incomplete = announced_secs - reached_secs > INCOMPLETE_SECS;
            if incomplete {
                tracing::warn!(
                    reached_secs,
                    announced_secs,
                    "incomplete file, end moved forward"
                );
            }
            state.voices.end(if incomplete {
                frame_at(reached_secs)
            } else {
                end
            });
            state.incomplete = incomplete;
            state.read_all = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::error::EngineError;
    use crate::library::write_source;

    #[test]
    fn what_was_read_before_a_seek_is_dropped_even_an_error() {
        let shared = Shared::new(
            Path::new("clip.mp4"),
            State::new(&[], 0.0),
            Box::new(|_| {}),
        );
        let old = shared.lock().generation;
        shared.update(|state| state.seek(1.0));
        let unreadable = || Err(EngineError::Read("illisible".into()));
        let store = |state: &mut State, _| state.read_all = true;
        deliver(&shared, old, unreadable(), store);
        deliver(&shared, old, Ok(Item::End { reached_secs: 0.0 }), store);
        assert!(!shared.lock().over() && !shared.lock().read_all);
        deliver(&shared, old + 1, Ok(Item::End { reached_secs: 0.0 }), store);
        assert!(shared.lock().read_all);
        deliver(&shared, old + 1, unreadable(), store);
        assert!(shared.lock().over());
    }

    #[test]
    fn without_sound_the_images_tell_how_far_the_file_was_read() -> Result<()> {
        let path = std::env::temp_dir().join(format!("palaclips-feed-{}.mp4", std::process::id()));
        write_source(&path, 1);
        let mut reader = Reader::open(&path)?;
        let base = reader.video().time_base;
        let mut state = State::new(&[], 0.0);
        let mut buffered = Vec::new();
        for _ in 0..10 {
            let packet = loop {
                if let item @ Item::Image(_) = reader.read()? {
                    break item;
                }
            };
            store(&mut state, packet, i64::MAX, |ts| {
                frame_at(seconds(ts, base))
            });
            buffered.push(state.voices.buffered());
        }
        drop(reader);
        std::fs::remove_file(&path)?;
        assert_eq!(
            buffered,
            (0..10).map(|image| image * 1_600).collect::<Vec<_>>()
        );
        Ok(())
    }

    #[test]
    fn an_incomplete_file_ends_where_its_content_stops() {
        for (reached_secs, last) in [(3.0, 3.0), (9.8, 10.0)] {
            let mut state = State::new(&[], 0.0);
            let end = Item::End { reached_secs };
            store(&mut state, end, frame_at(10.0), |ts| ts);
            assert!(state.read_all);
            assert_eq!(state.incomplete, reached_secs < 9.0);
            assert_eq!(state.voices.buffered() as i64, frame_at(last));
        }
    }
}

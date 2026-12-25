use std::collections::BTreeSet;
use std::fmt::Display;

use parking_lot::Mutex;

// The lists are read again and again: each problem is written once.
pub(crate) fn readable<T, E: Display>(what: &str, read: Result<T, E>) -> Option<T> {
    static TOLD: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    read.map_err(|error| {
        if TOLD.lock().insert(format!("{what}: {error}")) {
            tracing::warn!(%what, %error, "can not be read, missing from the list");
        }
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_log::logged;

    #[test]
    fn what_windows_cannot_read_is_left_out_and_written_once() {
        let read = || {
            [
                ("first output", Ok(1)),
                ("second output", Err("no longer there")),
                ("third output", Err("no longer there")),
                ("fourth output", Ok(4)),
            ]
        };
        let mut kept = Vec::new();
        let lines = logged(|| {
            for _ in 0..3 {
                kept.push(read().map(|(what, read)| readable(what, read)));
            }
            readable("second output", Err::<i32, _>("access denied"));
        });
        assert_eq!(kept, [[Some(1), None, None, Some(4)]; 3]);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].contains("second output") && lines[1].contains("third output"));
        assert!(lines[2].contains("access denied"));
    }
}

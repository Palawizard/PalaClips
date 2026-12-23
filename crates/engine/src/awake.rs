use crate::clock::Hns;
use crate::error::{EngineError, Result};

const LONGEST_PAUSE: Hns = Hns::from_millis(30_000);

// This clock goes on while the PC sleeps: https://learn.microsoft.com/windows/win32/sysinfo/acquiring-high-resolution-time-stamps
#[derive(Debug)]
pub struct AwakeWatch {
    seen: Hns,
}

impl AwakeWatch {
    pub fn new(seen: Hns) -> Self {
        Self { seen }
    }

    pub fn check(&mut self, now: Hns) -> Result<()> {
        let pause = now - self.seen;
        self.seen = self.seen.max(now);
        if pause > LONGEST_PAUSE {
            tracing::warn!(
                pause_s = pause.as_secs_f64(),
                "le PC était en veille ou figé"
            );
            return Err(EngineError::PcWasAsleep(pause));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Hns = Hns(5_000_000_000);

    #[test]
    fn a_busy_pc_is_awake_and_one_that_slept_is_said_so_once() {
        let mut awake = AwakeWatch::new(START);
        let busy = START + LONGEST_PAUSE;
        assert!(awake.check(busy).is_ok());
        let slept = busy + LONGEST_PAUSE + Hns(1);
        let pause = LONGEST_PAUSE + Hns(1);
        assert!(
            matches!(awake.check(slept), Err(EngineError::PcWasAsleep(found)) if found == pause)
        );
        assert!(awake.check(slept + Hns::from_millis(50)).is_ok());
    }

    #[test]
    fn an_older_time_does_not_move_the_watch_back() {
        let mut awake = AwakeWatch::new(START);
        assert!(awake.check(START - LONGEST_PAUSE).is_ok());
        assert!(awake.check(START + LONGEST_PAUSE).is_ok());
    }
}

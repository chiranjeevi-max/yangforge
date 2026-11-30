//! The integer simulated clock.
//!
//! The clock starts at 2026-01-01T00:00:00Z and advances in 10 ms ticks. No
//! event timestamp is read from wall time, so two runs with the same advance
//! calls produce identical bytes.

/// The start instant: 2026-01-01T00:00:00Z.
pub const START_NS: u64 = 1_767_225_600_000_000_000;

/// The default tick.
pub const TICK_NS: u64 = 10_000_000;

/// A monotonic simulated clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    now_ns: u64,
    start_ns: u64,
    tick_ns: u64,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    /// A clock at the architecture's start instant.
    pub fn new() -> Self {
        Self {
            now_ns: START_NS,
            start_ns: START_NS,
            tick_ns: TICK_NS,
        }
    }

    /// A clock with explicit bounds, used by tests and CLI overrides.
    pub fn with_start(start_ns: u64, tick_ns: u64) -> Self {
        Self {
            now_ns: start_ns,
            start_ns,
            tick_ns: tick_ns.max(1),
        }
    }

    /// The current instant.
    pub fn now_ns(&self) -> u64 {
        self.now_ns
    }

    /// The start instant.
    pub fn start_ns(&self) -> u64 {
        self.start_ns
    }

    /// The tick length.
    pub fn tick_ns(&self) -> u64 {
        self.tick_ns
    }

    /// The integer tick ordinal.
    pub fn tick(&self) -> u64 {
        self.now_ns / self.tick_ns
    }

    /// Advances by whole milliseconds and returns the new instant.
    pub fn advance_ms(&mut self, ms: u64) -> u64 {
        let delta = ms.saturating_mul(1_000_000);
        self.now_ns = self.now_ns.saturating_add(delta);
        self.now_ns
    }

    /// Advances to a tick ordinal if it is ahead.
    pub fn advance_to_tick(&mut self, tick: u64) -> u64 {
        let target = tick.saturating_mul(self.tick_ns);
        if target > self.now_ns {
            self.now_ns = target;
        }
        self.now_ns
    }

    /// Whole milliseconds since the start.
    pub fn elapsed_ms(&self) -> u64 {
        self.now_ns.saturating_sub(self.start_ns) / 1_000_000
    }
}

/// A deterministic sample ordinal for a due interval.
pub fn due_ordinal(elapsed_ms: u64, interval_ms: u64) -> u64 {
    if interval_ms == 0 {
        return 0;
    }
    elapsed_ms / interval_ms
}

#[cfg(test)]
mod tests {
    use super::{Clock, START_NS, due_ordinal};

    #[test]
    fn the_clock_starts_at_the_architecture_instant() {
        assert_eq!(Clock::new().now_ns(), START_NS);
    }

    #[test]
    fn advancing_is_saturating_and_tick_based() {
        let mut clock = Clock::new();
        clock.advance_ms(25);
        assert_eq!(clock.tick(), (START_NS / 10_000_000).saturating_add(2));
        assert_eq!(clock.elapsed_ms(), 25);
    }

    #[test]
    fn a_due_ordinal_counts_completed_intervals() {
        assert_eq!(due_ordinal(999, 100), 9);
        assert_eq!(due_ordinal(1000, 100), 10);
        assert_eq!(due_ordinal(5, 0), 0);
    }
}

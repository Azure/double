//! What the watcher reads from its surroundings: the time.
use azure_double_ambient::SystemClock;
use std::time::UNIX_EPOCH;

/// The time the watcher uses.
pub(crate) enum World {
    Host(SystemClock),
    /// A time a test set, which doesn't move.
    Fixed(u64),
}

impl World {
    /// The host's clock, or the time `fixed` gives.
    pub(crate) fn new(fixed: Option<u64>) -> Self {
        fixed.map_or_else(|| Self::Host(SystemClock::new()), Self::Fixed)
    }

    /// The time, in seconds since the Unix epoch.
    pub(crate) fn now(&self) -> u64 {
        match self {
            Self::Host(clock) => clock
                .now()
                .system
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            Self::Fixed(seconds) => *seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_clock_doesnt_move() {
        assert_eq!(World::new(Some(5)).now(), 5);
        assert!(World::new(None).now() > 1_600_000_000);
    }
}

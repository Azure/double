//! What a watcher reads from its surroundings: the time and random numbers. The pull request
//! watcher, the pull request fixer, and `human-review` include this file.
use azure_double_ambient::{Randomness, SystemClock};
use std::{
    thread,
    time::{Duration, UNIX_EPOCH},
};

/// The time and the random numbers a watcher uses.
pub(crate) struct World {
    clock: Clock,
    randomness: Randomness,
}

enum Clock {
    Host(SystemClock),
    /// A time a test set, which moves only when the watcher sleeps.
    Fixed(u64),
}

impl World {
    /// The host's clock, or the time `fixed` gives, and random numbers from `seed`, or from a
    /// seed drawn from the host.
    pub(crate) fn new(fixed: Option<u64>, seed: Option<u64>) -> Self {
        Self {
            clock: fixed.map_or_else(|| Clock::Host(SystemClock::new()), Clock::Fixed),
            randomness: seed.map_or_else(Randomness::new, Randomness::from_seed),
        }
    }

    /// The time, in seconds since the Unix epoch.
    pub(crate) fn now(&self) -> u64 {
        match &self.clock {
            Clock::Host(clock) => clock
                .now()
                .system
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            Clock::Fixed(seconds) => *seconds,
        }
    }

    /// Waits `seconds`. A test's clock moves on by `seconds` at once instead.
    pub(crate) fn sleep(&mut self, seconds: u64) {
        match &mut self.clock {
            Clock::Host(_) => thread::sleep(Duration::from_secs(seconds)),
            Clock::Fixed(now) => *now = now.saturating_add(seconds),
        }
    }

    /// A random number from 0 to `most`. `Randomness` hands out GUIDs, the catalog's one source
    /// of reproducible random values, so this draws from a GUID's last 48 bits, which hold no
    /// version or variant bits. That covers any wait in seconds.
    pub(crate) fn random(&mut self, most: u64) -> u64 {
        let bits = self.randomness.next_guid().as_u128() & 0xFFFF_FFFF_FFFF;
        let draw = u64::try_from(bits).unwrap_or(u64::MAX);
        draw % most.saturating_add(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_clock_and_seed_repeat() {
        let mut first = World::new(Some(5), Some(42));
        let mut second = World::new(Some(5), Some(42));
        assert_eq!(first.now(), 5);
        let draws: Vec<u64> = (0..8).map(|_| first.random(100)).collect();
        assert_eq!(
            draws,
            (0..8).map(|_| second.random(100)).collect::<Vec<_>>()
        );
        assert!(draws.iter().all(|draw| *draw <= 100));
        assert_eq!(first.random(0), 0);
    }
}

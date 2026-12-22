//! The service clock that one host shares with every provider it serves.

use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::SystemTime;

use azure_double_state::{Precondition, Store, Version};

use crate::time::{Clock, ClockReading, HostTime, SystemClock};

/// The one key the clock's store holds.
const KEY: &str = "clock";

/// A handle to the clock that a host and its providers read for service time.
///
/// Every clone reads and changes the same clock, so a token one provider issues and the lifetime
/// check another provider makes agree on the time. A new clock follows the host until a test sets
/// or stops it. The operations are the ones
/// [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md#clock-operations)
/// defines.
///
/// The clock is versioned. Each change gets a new version and a change can require the version
/// its caller last read, so two tests that change the clock at once never overwrite each other
/// unknowingly. No change takes a lock: a change that loses a race reads the clock again and
/// retries.
///
/// # Examples
///
/// Stop the clock, then move it past a ten-minute lifetime without waiting.
///
/// ```
/// use std::time::Duration;
///
/// use azure_double_ambient::{ClockMode, ServiceClock};
///
/// let clock = ServiceClock::new();
/// let issuer = clock.clone();
/// let issued = clock.stop(None)?.reading.instant;
/// clock.set(issued + Duration::from_secs(601), None)?;
///
/// assert_eq!(issuer.now(), issued + Duration::from_secs(601));
/// assert_eq!(issuer.read().reading.mode, ClockMode::OverriddenStopped);
/// # Ok::<(), azure_double_ambient::StaleClock>(())
/// ```
#[derive(Clone, Debug)]
pub struct ServiceClock {
    store: Arc<Store<State>>,
    host: SystemClock,
}

/// The clock's one entry: its mode and instant, and the latest instants it showed before it was
/// changed.
#[derive(Clone, Debug)]
struct State {
    clock: Clock,
    peaks: Arc<[Peak]>,
}

/// The instant the clock showed when a change replaced `version`: the latest instant that version
/// reached, since a version's instant only moves forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Peak {
    version: u64,
    instant: SystemTime,
}

/// The clock as one caller reads it: the current instant and version, and the latest instant the
/// clock has shown since each earlier version.
///
/// Moving time backward keeps completed effects, as
/// [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md#scheduled-evaluations)
/// requires. A deadline that service time reached after a version stays reached when a later
/// change moves the clock back before it, so work timed on the clock never un-completes.
///
/// # Examples
///
/// A deadline reached once stays reached after the clock moves back.
///
/// ```
/// use std::time::Duration;
///
/// use azure_double_ambient::ServiceClock;
///
/// let clock = ServiceClock::new();
/// let start = clock.stop(None)?.reading.instant;
/// let begun = clock.progress();
/// let due = start + Duration::from_secs(10);
/// assert!(!begun.reached(due, begun.version()));
///
/// clock.set(due, None)?;
/// clock.set(start, None)?;
/// let later = clock.progress();
/// assert_eq!(later.now(), start);
/// assert!(later.reached(due, begun.version()));
/// # Ok::<(), azure_double_ambient::StaleClock>(())
/// ```
#[derive(Clone, Debug)]
pub struct Progress {
    now: SystemTime,
    version: u64,
    peaks: Arc<[Peak]>,
}

impl Progress {
    /// The current service instant.
    #[must_use]
    pub const fn now(&self) -> SystemTime {
        self.now
    }

    /// The clock's version, which work timed from [`now`](Self::now) records as its start.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Whether service time has reached `deadline` at any point since the clock's version was
    /// `since`, including now.
    #[must_use]
    pub fn reached(&self, deadline: SystemTime, since: u64) -> bool {
        self.now >= deadline
            || self
                .peaks
                .iter()
                .find(|peak| peak.version >= since)
                .is_some_and(|peak| peak.instant >= deadline)
    }
}

/// A clock reading and the version of the clock that produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceReading {
    /// The service instant and the clock's mode.
    pub reading: ClockReading,
    /// The clock's version, which a later change can require.
    pub version: u64,
}

/// A change required a version the clock no longer has, and the clock is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaleClock {
    /// The clock's version when the change checked it.
    pub current: u64,
}

impl fmt::Display for StaleClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the clock is at version {}", self.current)
    }
}

impl Error for StaleClock {}

impl Default for ServiceClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ServiceClock {
    /// Creates a clock that follows the host.
    #[must_use]
    pub fn new() -> Self {
        Self::with_initial(SystemClock::new(), Clock::default())
    }

    /// Creates a service clock using a supplied host time base and initial clock state.
    #[must_use]
    pub fn with_initial(host: SystemClock, clock: Clock) -> Self {
        let store = Store::new();
        let state = State {
            clock,
            peaks: Arc::from([]),
        };
        // A new store has no entry, so the first write can't fail.
        let _ = store.put(KEY, state, Precondition::Absent);
        Self {
            store: Arc::new(store),
            host,
        }
    }

    /// Returns the current service instant.
    #[must_use]
    pub fn now(&self) -> SystemTime {
        self.read().reading.instant
    }

    /// Returns the current service instant, the clock's mode, and its version.
    #[must_use]
    pub fn read(&self) -> ServiceReading {
        let (state, version) = self.current();
        ServiceReading {
            reading: state.clock.read(self.host.now()),
            version: version.get(),
        }
    }

    /// Returns the current service instant and version, with the latest instants the clock showed
    /// before each change, so a caller can tell whether a deadline was ever reached.
    #[must_use]
    pub fn progress(&self) -> Progress {
        let (state, version) = self.current();
        Progress {
            now: state.clock.read(self.host.now()).instant,
            version: version.get(),
            peaks: state.peaks,
        }
    }

    /// Sets the service instant and keeps the clock running or stopped.
    ///
    /// # Errors
    ///
    /// Returns [`StaleClock`] if `if_match` names a version the clock no longer has.
    pub fn set(
        &self,
        instant: SystemTime,
        if_match: Option<u64>,
    ) -> Result<ServiceReading, StaleClock> {
        self.change(if_match, |clock, host| clock.set(instant, host))
    }

    /// Stops the clock at the current service instant.
    ///
    /// # Errors
    ///
    /// Returns [`StaleClock`] if `if_match` names a version the clock no longer has.
    pub fn stop(&self, if_match: Option<u64>) -> Result<ServiceReading, StaleClock> {
        self.change(if_match, Clock::stop)
    }

    /// Resumes a stopped clock from the instant where it stopped. A running clock is unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`StaleClock`] if `if_match` names a version the clock no longer has.
    pub fn run(&self, if_match: Option<u64>) -> Result<ServiceReading, StaleClock> {
        self.change(if_match, Clock::run)
    }

    /// Makes the clock follow the host again, running.
    ///
    /// # Errors
    ///
    /// Returns [`StaleClock`] if `if_match` names a version the clock no longer has.
    pub fn synchronize(&self, if_match: Option<u64>) -> Result<ServiceReading, StaleClock> {
        self.change(if_match, |clock, _| clock.synchronize())
    }

    fn current(&self) -> (State, Version) {
        let entry = self
            .store
            .get(KEY)
            .expect("the clock's entry is written when the clock is created and never deleted");
        ((*entry.value).clone(), entry.version)
    }

    /// Applies `operation` at the clock's current version, retrying when another change wins the
    /// race, unless the caller required a version.
    fn change(
        &self,
        if_match: Option<u64>,
        operation: impl Fn(&mut Clock, HostTime),
    ) -> Result<ServiceReading, StaleClock> {
        loop {
            let (state, version) = self.current();
            if let Some(expected) = if_match
                && expected != version.get()
            {
                return Err(StaleClock {
                    current: version.get(),
                });
            }
            let host = self.host.now();
            let mut clock = state.clock;
            let left = Peak {
                version: version.get(),
                instant: clock.read(host).instant,
            };
            operation(&mut clock, host);
            let state = State {
                clock,
                peaks: with_peak(&state.peaks, left),
            };
            match self.store.put(KEY, state, Precondition::Matches(version)) {
                Ok(written) => {
                    return Ok(ServiceReading {
                        reading: clock.read(host),
                        version: written.get(),
                    });
                }
                Err(failed) if if_match.is_some() => {
                    return Err(StaleClock {
                        current: failed.current.map_or(0, Version::get),
                    });
                }
                Err(_) => {}
            }
        }
    }
}

/// `peaks` with `left` added. A peak that a later one reaches or passes can't decide any
/// [`Progress::reached`], so the list keeps only peaks whose instants fall as versions rise.
fn with_peak(peaks: &[Peak], left: Peak) -> Arc<[Peak]> {
    peaks
        .iter()
        .copied()
        .filter(|peak| peak.instant > left.instant)
        .chain([left])
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::ServiceClock;

    #[test]
    fn a_deadline_reached_before_a_rewind_stays_reached() {
        let clock = ServiceClock::new();
        let start = clock.stop(None).expect("stops").reading.instant;
        let begun = clock.progress();
        let due = start + Duration::from_secs(10);

        clock.set(due - Duration::from_secs(1), None).expect("set");
        assert!(!clock.progress().reached(due, begun.version()), "before");
        clock.set(due, None).expect("set");
        clock
            .set(start - Duration::from_hours(1), None)
            .expect("set");
        clock.set(start, None).expect("set");
        let after = clock.progress();
        assert!(
            after.reached(due, begun.version()),
            "reached once, then rewound"
        );
        assert!(
            !after.reached(due, after.version()),
            "work timed after the rewind counts from the rewound instant"
        );
    }

    #[test]
    fn work_started_after_a_rewind_waits_for_its_own_deadline() {
        let clock = ServiceClock::new();
        let start = clock.stop(None).expect("stops").reading.instant;
        clock
            .set(start + Duration::from_hours(1), None)
            .expect("set");
        clock.set(start, None).expect("set");
        let begun = clock.progress();
        let due = start + Duration::from_secs(10);
        assert!(!begun.reached(due, begun.version()));
        clock.set(due, None).expect("set");
        assert!(clock.progress().reached(due, begun.version()));
    }
}

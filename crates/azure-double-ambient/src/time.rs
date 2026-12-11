//! Time: the clock that supplies the current instant to service behavior.

use std::time::{Duration, Instant, SystemTime};

/// One reading of the host's clocks, passed to a [`Clock`] each time it needs the host.
///
/// [`SystemClock::now`] produces readings of the real host. Tests construct readings directly, so
/// they control the host time a clock sees without changing the host clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostTime {
    /// The host system clock's UTC time, which moves when the system clock is adjusted.
    pub system: SystemTime,
    /// Time elapsed on the host's monotonic clock since a fixed origin. System-clock adjustments
    /// don't change it.
    pub monotonic: Duration,
}

/// The reader of the host's system and monotonic clocks.
///
/// Copies share one monotonic origin, so a process creates one `SystemClock` and passes copies to
/// the code that reads the host.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Creates a reader whose monotonic origin is the current host instant.
    #[must_use]
    pub fn new() -> Self {
        let (_, origin) = read_host_clocks();
        Self { origin }
    }

    /// Reads the host's system and monotonic clocks.
    #[must_use]
    pub fn now(&self) -> HostTime {
        let (system, instant) = read_host_clocks();
        HostTime {
            system,
            monotonic: instant.saturating_duration_since(self.origin),
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "SystemClock is the only reader of the host clocks for service code. Service \
              code reads time from a Clock, which takes host readings as values so tests can \
              inject them."
)]
fn read_host_clocks() -> (SystemTime, Instant) {
    (SystemTime::now(), Instant::now())
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

/// One environment's clock.
///
/// A new clock is system-synchronized: it follows the host system clock, including adjustments.
/// [`set`](Self::set) and [`stop`](Self::stop) override it for this environment until
/// [`synchronize`](Self::synchronize) rejoins the host. Each operation takes the current
/// [`HostTime`] instead of reading the host itself.
///
/// ```
/// use std::time::{Duration, SystemTime};
///
/// use azure_double_ambient::{Clock, ClockMode, HostTime};
///
/// let host = HostTime { system: SystemTime::UNIX_EPOCH, monotonic: Duration::ZERO };
/// let mut clock = Clock::default();
/// assert_eq!(clock.read(host).mode, ClockMode::SystemSynchronized);
///
/// let instant = SystemTime::UNIX_EPOCH + Duration::from_secs(60);
/// clock.set(instant, host);
/// let later = HostTime { system: host.system, monotonic: Duration::from_secs(5) };
/// assert_eq!(clock.read(later).instant, instant + Duration::from_secs(5));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    source: Source,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Source {
    #[default]
    System,
    Running {
        from: SystemTime,
        anchor: Duration,
    },
    Stopped {
        at: SystemTime,
    },
}

/// The source a clock reads its time from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockMode {
    /// Follows the host system clock, including its adjustments.
    SystemSynchronized,
    /// Advances from an explicit instant at the rate of the host's monotonic clock.
    OverriddenRunning,
    /// Stays at an explicit instant.
    OverriddenStopped,
}

/// The result of reading a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockReading {
    /// The clock's current UTC instant.
    pub instant: SystemTime,
    /// The source the instant came from.
    pub mode: ClockMode,
}

impl Clock {
    /// Returns the current instant and mode.
    ///
    /// # Panics
    ///
    /// Panics if a running override advances past the latest instant [`SystemTime`] represents.
    #[must_use]
    pub fn read(&self, host: HostTime) -> ClockReading {
        let (instant, mode) = match self.source {
            Source::System => (host.system, ClockMode::SystemSynchronized),
            Source::Running { from, anchor } => (
                from + host.monotonic.saturating_sub(anchor),
                ClockMode::OverriddenRunning,
            ),
            Source::Stopped { at } => (at, ClockMode::OverriddenStopped),
        };
        ClockReading { instant, mode }
    }

    /// Sets the clock to `instant`, forward or backward, and keeps its running or stopped mode.
    ///
    /// A running clock advances from `instant` at the rate of the host's monotonic clock, so
    /// later system-clock adjustments don't change it.
    pub fn set(&mut self, instant: SystemTime, host: HostTime) {
        self.source = match self.source {
            Source::Stopped { .. } => Source::Stopped { at: instant },
            Source::System | Source::Running { .. } => Source::Running {
                from: instant,
                anchor: host.monotonic,
            },
        };
    }

    /// Records the current instant and stops advancement.
    pub fn stop(&mut self, host: HostTime) {
        let at = self.read(host).instant;
        self.source = Source::Stopped { at };
    }

    /// Resumes advancement from the recorded instant of a stopped clock.
    ///
    /// A running or system-synchronized clock keeps its source.
    pub fn run(&mut self, host: HostTime) {
        if let Source::Stopped { at } = self.source {
            self.source = Source::Running {
                from: at,
                anchor: host.monotonic,
            };
        }
    }

    /// Follows the host system clock again and resumes running.
    pub fn synchronize(&mut self) {
        self.source = Source::System;
    }
}

/// An instant at which something expires or becomes valid, such as a token's `exp` or `nbf`.
///
/// A deadline is reached at its instant and stays reached afterward. That matches the JSON Web
/// Token rules: a token is expired from its
/// [`exp`](https://www.rfc-editor.org/rfc/rfc7519#section-4.1.4) instant onward and valid from its
/// [`nbf`](https://www.rfc-editor.org/rfc/rfc7519#section-4.1.5) instant onward.
///
/// ```
/// use std::time::{Duration, SystemTime};
///
/// use azure_double_ambient::Deadline;
///
/// let exp = Deadline::at(SystemTime::UNIX_EPOCH + Duration::from_secs(3600));
/// assert!(!exp.is_reached(exp.instant() - Duration::from_nanos(1)));
/// assert!(exp.is_reached(exp.instant()));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deadline {
    instant: SystemTime,
}

impl Deadline {
    /// Creates a deadline at `instant`.
    #[must_use]
    pub const fn at(instant: SystemTime) -> Self {
        Self { instant }
    }

    /// Returns the deadline's instant.
    #[must_use]
    pub const fn instant(self) -> SystemTime {
        self.instant
    }

    /// Returns whether `now` is at or after the deadline.
    #[must_use]
    pub fn is_reached(self, now: SystemTime) -> bool {
        now >= self.instant
    }
}

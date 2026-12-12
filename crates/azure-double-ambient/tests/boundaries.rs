//! Token deadlines on each clock mode, at the instants immediately before, at, and after each
//! deadline.
//!
//! A token is valid from its `nbf` instant and expired from its `exp` instant, so each deadline
//! is reached at its instant, as
//! [RFC 7519 section 4.1.4](https://www.rfc-editor.org/rfc/rfc7519#section-4.1.4) and
//! [section 4.1.5](https://www.rfc-editor.org/rfc/rfc7519#section-4.1.5) define.

#[path = "support/host.rs"]
mod host;

use std::time::{Duration, SystemTime};

use azure_double_ambient::{Clock, ClockMode, Deadline};
use host::{host, start};

const REACHED_AROUND: [bool; 3] = [false, true, true];

/// The smallest step between two `SystemTime` values on this platform: 1 ns on Unix, 100 ns on
/// Windows. Windows counts system time in 100 ns intervals and drops any smaller part of a
/// `Duration` added to or subtracted from it, so a smaller step leaves the time unchanged there.
fn tick() -> Duration {
    let at = start();
    (1..=1_000_000)
        .map(Duration::from_nanos)
        .find(|step| at + *step != at && at - *step != at)
        .expect("SystemTime resolves at least one millisecond")
}

/// The `nbf` and `exp` deadlines of a token issued at `start()` for one hour.
fn token_deadlines() -> [Deadline; 2] {
    [
        Deadline::at(start()),
        Deadline::at(start() + Duration::from_hours(1)),
    ]
}

/// Whether `deadline` is reached at the instants immediately before, at, and after it, each read
/// from the clock that `clock_at` sets to that instant.
fn reached_around(deadline: Deadline, clock_at: impl Fn(SystemTime) -> SystemTime) -> [bool; 3] {
    let at = deadline.instant();
    let tick = tick();
    [at - tick, at, at + tick].map(|instant| deadline.is_reached(clock_at(instant)))
}

#[test]
fn token_deadlines_on_synchronized_clock() {
    let clock = Clock::default();
    for deadline in token_deadlines() {
        let reached = reached_around(deadline, |instant| {
            let now = clock.read(host(instant, Duration::ZERO));
            assert_eq!(now.mode, ClockMode::SystemSynchronized);
            now.instant
        });
        assert_eq!(reached, REACHED_AROUND, "{deadline:?}");
    }
}

#[test]
fn token_deadlines_on_stopped_clock() {
    let then = host(start(), Duration::ZERO);
    let later = host(start() + Duration::from_hours(2), Duration::from_hours(2));
    for deadline in token_deadlines() {
        let reached = reached_around(deadline, |instant| {
            let mut clock = Clock::default();
            clock.stop(then);
            clock.set(instant, then);
            let now = clock.read(later);
            assert_eq!(now.mode, ClockMode::OverriddenStopped);
            now.instant
        });
        assert_eq!(reached, REACHED_AROUND, "{deadline:?}");
    }
}

/// A running override advances with the host's monotonic clock, one [`tick`] at a time across the
/// deadline, while the host system time stays hours away.
#[test]
fn token_deadlines_on_running_clock() {
    let anchor = Duration::from_secs(10);
    let elsewhere = start() - Duration::from_hours(5);
    let tick = tick();
    for deadline in token_deadlines() {
        let mut clock = Clock::default();
        clock.set(deadline.instant() - tick, host(elsewhere, anchor));
        let reached = [anchor, anchor + tick, anchor + 2 * tick].map(|monotonic| {
            let now = clock.read(host(elsewhere, monotonic));
            assert_eq!(now.mode, ClockMode::OverriddenRunning);
            deadline.is_reached(now.instant)
        });
        assert_eq!(reached, REACHED_AROUND, "{deadline:?}");
    }
}

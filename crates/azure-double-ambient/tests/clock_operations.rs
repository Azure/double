//! Clock operations: Set, Stop, Run, and Synchronize, through injected host readings.

#[path = "support/host.rs"]
mod host;

use std::time::{Duration, SystemTime};

use azure_double_ambient::{Clock, ClockMode, ClockReading};
use host::{host, start};

fn reading(instant: SystemTime, mode: ClockMode) -> ClockReading {
    ClockReading { instant, mode }
}

#[test]
fn synchronize_rejoins_host_time() {
    let mut clock = Clock::default();
    clock.set(
        start() - Duration::from_hours(24),
        host(start(), Duration::ZERO),
    );
    clock.synchronize();
    let now = host(start() + Duration::from_secs(5), Duration::from_secs(5));
    assert_eq!(
        clock.read(now),
        reading(now.system, ClockMode::SystemSynchronized)
    );
}

#[test]
fn set_running_clock_advances_with_monotonic_time_only() {
    let mut clock = Clock::default();
    let selected = start() + Duration::from_hours(24);
    clock.set(selected, host(start(), Duration::from_secs(10)));
    let adjusted = host(start() - Duration::from_hours(1), Duration::from_secs(12));
    assert_eq!(
        clock.read(adjusted),
        reading(
            selected + Duration::from_secs(2),
            ClockMode::OverriddenRunning
        )
    );
}

#[test]
fn set_keeps_stopped_mode() {
    let mut clock = Clock::default();
    clock.stop(host(start(), Duration::ZERO));
    let selected = start() - Duration::from_hours(1);
    clock.set(selected, host(start(), Duration::ZERO));
    let later = host(start() + Duration::from_hours(1), Duration::from_hours(1));
    assert_eq!(
        clock.read(later),
        reading(selected, ClockMode::OverriddenStopped)
    );
}

#[test]
fn stop_records_instant_and_run_resumes_from_it() {
    let mut clock = Clock::default();
    clock.stop(host(start(), Duration::from_secs(5)));
    let resumed = Duration::from_secs(3605);
    let paused = host(start() + Duration::from_hours(1), resumed);
    assert_eq!(
        clock.read(paused),
        reading(start(), ClockMode::OverriddenStopped)
    );

    clock.run(paused);
    let later = host(
        start() + Duration::from_hours(2),
        resumed + Duration::from_secs(7),
    );
    assert_eq!(
        clock.read(later),
        reading(
            start() + Duration::from_secs(7),
            ClockMode::OverriddenRunning
        )
    );
}

#[test]
fn run_keeps_synchronized_clock_synchronized() {
    let mut clock = Clock::default();
    clock.run(host(start(), Duration::ZERO));
    let now = host(start() + Duration::from_hours(1), Duration::from_hours(1));
    assert_eq!(
        clock.read(now),
        reading(now.system, ClockMode::SystemSynchronized)
    );
}

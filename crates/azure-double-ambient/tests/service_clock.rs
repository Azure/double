//! The service clock: one clock that every holder of a handle reads and changes.
//!
//! The clock's arithmetic has its own tests with injected host readings. These check what the
//! handle adds: every clone reads the same clock, each operation reports the reading it produced,
//! a change at a stale version changes nothing, and changes that race never lose one another.

use std::thread;
use std::time::{Duration, SystemTime};

use azure_double_ambient::{ClockMode, ServiceClock, StaleClock, SystemClock};

/// 2030-01-02T03:04:05Z, a fixed instant far from the host's.
fn selected() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_893_553_445)
}

fn host_now() -> SystemTime {
    SystemClock::new().now().system
}

#[test]
fn a_new_service_clock_follows_the_host() {
    let clock = ServiceClock::new();
    let before = host_now();
    let reading = clock.read();
    let after = host_now();
    assert_eq!(reading.reading.mode, ClockMode::SystemSynchronized);
    assert!(
        (before..=after).contains(&reading.reading.instant),
        "{reading:?}"
    );
}

#[test]
fn every_clone_reads_the_clock_any_clone_changes() {
    let issuer = ServiceClock::new();
    let checker = issuer.clone();
    checker.stop(None).expect("no version is required");
    checker
        .set(selected(), None)
        .expect("no version is required");
    assert_eq!(issuer.now(), selected());
    assert_eq!(issuer.read().reading.mode, ClockMode::OverriddenStopped);
    issuer.synchronize(None).expect("no version is required");
    assert_eq!(checker.read().reading.mode, ClockMode::SystemSynchronized);
}

#[test]
fn set_stop_run_and_synchronize_report_what_they_did() {
    let clock = ServiceClock::new();

    let set = clock.set(selected(), None).expect("set");
    assert_eq!(set.reading.mode, ClockMode::OverriddenRunning);
    assert!(set.reading.instant >= selected());
    assert!(set.reading.instant < selected() + Duration::from_secs(60));

    let stopped = clock.stop(None).expect("stop");
    assert_eq!(stopped.reading.mode, ClockMode::OverriddenStopped);
    thread::sleep(Duration::from_millis(20));
    assert_eq!(
        clock.now(),
        stopped.reading.instant,
        "a stopped clock stays"
    );

    let later = selected() + Duration::from_secs(601);
    let moved = clock.set(later, None).expect("set while stopped");
    assert_eq!(moved.reading.instant, later, "set keeps the stopped mode");
    assert_eq!(moved.reading.mode, ClockMode::OverriddenStopped);

    let running = clock.run(None).expect("run");
    assert_eq!(running.reading.mode, ClockMode::OverriddenRunning);
    assert!(running.reading.instant >= later);

    let before = host_now();
    let synchronized = clock.synchronize(None).expect("synchronize");
    let after = host_now();
    assert_eq!(synchronized.reading.mode, ClockMode::SystemSynchronized);
    assert!((before..=after).contains(&synchronized.reading.instant));
}

#[test]
fn each_change_has_a_new_version_and_a_stale_version_changes_nothing() {
    let clock = ServiceClock::new();
    let first = clock.read().version;
    let stopped = clock.stop(Some(first)).expect("the version is current");
    assert!(stopped.version > first);
    assert_eq!(clock.read().version, stopped.version);

    let refused = clock.set(selected(), Some(first));
    assert_eq!(
        refused,
        Err(StaleClock {
            current: stopped.version
        })
    );
    assert_eq!(
        clock.now(),
        stopped.reading.instant,
        "the clock is unchanged"
    );
    assert_eq!(clock.read().reading.mode, ClockMode::OverriddenStopped);
}

#[test]
fn reading_changes_no_version() {
    let clock = ServiceClock::new();
    let version = clock.read().version;
    let _ = clock.now();
    assert_eq!(clock.read().version, version);
}

#[test]
fn changes_that_race_are_each_applied_once() {
    const WRITERS: u64 = 8;
    const ROUNDS: u64 = 50;
    let clock = ServiceClock::new();
    let start = clock.read().version;
    thread::scope(|scope| {
        for writer in 0..WRITERS {
            let clock = clock.clone();
            scope.spawn(move || {
                for round in 0..ROUNDS {
                    let instant = selected() + Duration::from_secs(writer * ROUNDS + round);
                    clock.set(instant, None).expect("no version is required");
                }
            });
        }
    });
    assert_eq!(clock.read().version, start + WRITERS * ROUNDS);
}

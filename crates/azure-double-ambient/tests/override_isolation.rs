//! An override in one environment leaves other environments and the host unchanged.
//!
//! Each source takes the host's values as arguments and holds no reference to the host, so an
//! override can't change an injected host value. The system clock test checks the real host
//! clock as well.

#[path = "support/host.rs"]
mod host;

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use azure_double_ambient::{
    Clock, ClockMode, ClockReading, Location, Randomness, Region, Space, SystemClock,
};
use host::{host, start};

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const ENVIRONMENT_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7));
const ATTEMPT_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 9));

fn reading(instant: std::time::SystemTime, mode: ClockMode) -> ClockReading {
    ClockReading { instant, mode }
}

#[test]
fn clock_override_leaves_other_environments_unchanged() {
    let now = host(start(), Duration::from_secs(10));
    let mut first = Clock::default();
    let second = Clock::default();

    let earlier = start() - Duration::from_hours(24);
    first.set(earlier, now);
    assert_eq!(
        first.read(now),
        reading(earlier, ClockMode::OverriddenRunning)
    );
    assert_eq!(
        second.read(now),
        reading(now.system, ClockMode::SystemSynchronized)
    );

    first.stop(now);
    assert_eq!(
        first.read(now),
        reading(earlier, ClockMode::OverriddenStopped)
    );
    assert_eq!(
        second.read(now),
        reading(now.system, ClockMode::SystemSynchronized)
    );
}

/// After an override a century ahead, the host reading is still later than `start()` and within
/// a year of the reading before the override. The year leaves room for adjustments to the host
/// clock between the readings.
#[test]
fn clock_override_leaves_host_system_clock_unchanged() {
    const YEAR: Duration = Duration::from_hours(365 * 24);
    let system = SystemClock::new();
    let mut overridden = Clock::default();

    let first = system.now();
    overridden.set(first.system + 100 * YEAR, first);
    let second = system.now();

    assert!(second.system > start(), "{second:?}");
    assert!(second.system < first.system + YEAR, "{second:?}");
    assert_eq!(overridden.read(second).mode, ClockMode::OverriddenRunning);
}

#[test]
fn location_override_leaves_other_environments_unchanged() {
    let seattle = Location::new("Seattle");
    let tokyo = Location::new("Tokyo");
    let mut first = Space::default();
    let second = Space::default();

    first.set_location(tokyo.clone());
    assert_eq!(first.location(Some(&seattle)), Some(&tokyo));
    assert_eq!(first.location(None), Some(&tokyo));
    assert_eq!(second.location(Some(&seattle)), Some(&seattle));

    first.use_system_location();
    assert_eq!(first.location(Some(&seattle)), Some(&seattle));
    assert_eq!(first.location(None), None);
}

#[test]
fn network_address_override_leaves_other_environments_unchanged() {
    let mut first = Space::default();
    let second = Space::default();

    first.set_network_address(ENVIRONMENT_ADDRESS);
    assert_eq!(first.network_address(LOOPBACK, None), ENVIRONMENT_ADDRESS);
    assert_eq!(second.network_address(LOOPBACK, None), LOOPBACK);

    first.use_connection_address();
    assert_eq!(first.network_address(LOOPBACK, None), LOOPBACK);
}

#[test]
fn request_address_leaves_environment_unchanged() {
    let mut first = Space::default();
    let second = Space::default();
    first.set_network_address(ENVIRONMENT_ADDRESS);

    for space in [&first, &second] {
        assert_eq!(
            space.network_address(LOOPBACK, Some(ATTEMPT_ADDRESS)),
            ATTEMPT_ADDRESS
        );
    }
    assert_eq!(first.network_address(LOOPBACK, None), ENVIRONMENT_ADDRESS);
    assert_eq!(second.network_address(LOOPBACK, None), LOOPBACK);
}

#[test]
fn region_belongs_to_one_environment() {
    let mut first = Space::default();
    let second = Space::default();
    assert_eq!(first.region(), None);

    first.set_region(Region::new("westus2"));
    assert_eq!(first.region().map(Region::as_str), Some("westus2"));
    assert_eq!(second.region(), None);
}

#[test]
fn seed_override_leaves_other_environments_unchanged() {
    let mut first = Randomness::from_seed(7);
    let mut second = Randomness::from_seed(7);
    let mut control = Randomness::from_seed(7);

    first.next_guid();
    first.set_seed(99);

    assert_eq!(first.seed(), 99);
    assert_eq!(second.seed(), 7);
    for _ in 0..3 {
        assert_eq!(second.next_guid(), control.next_guid());
    }
}

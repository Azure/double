//! A new environment follows the host: its clock follows injected changes to the host system
//! time, its location follows injected changes to the host's configured location, and its caller
//! network address is the connection's source address.

#[path = "support/host.rs"]
mod host;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use azure_double_ambient::{Clock, ClockMode, ClockReading, Location, Space, SystemClock};
use host::{host, start};

#[test]
fn new_clock_follows_host_system_time() {
    let clock = Clock::default();
    let adjustments = [
        host(start(), Duration::from_secs(1)),
        host(start() + Duration::from_secs(90), Duration::from_secs(2)),
        host(start() - Duration::from_hours(1), Duration::from_secs(3)),
    ];
    for now in adjustments {
        assert_eq!(
            clock.read(now),
            ClockReading {
                instant: now.system,
                mode: ClockMode::SystemSynchronized,
            }
        );
    }
}

#[test]
fn new_space_follows_host_location() {
    let space = Space::default();
    let seattle = Location::new("Seattle");
    let paris = Location::new("Paris");
    assert_eq!(space.location(Some(&seattle)), Some(&seattle));
    assert_eq!(space.location(Some(&paris)), Some(&paris));
    assert_eq!(space.location(None), None);
}

#[test]
fn new_space_uses_connection_address() {
    let space = Space::default();
    let connections = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V4(Ipv4Addr::new(10, 88, 0, 2)),
    ];
    for connection in connections {
        assert_eq!(space.network_address(connection, None), connection);
    }
}

/// A real host reading is later than `start()`, and a new clock reports it.
#[test]
fn system_clock_reads_host_clocks() {
    let system = SystemClock::new();
    let first = system.now();
    let second = system.now();
    assert!(first.system > start(), "{first:?}");
    assert!(first.monotonic <= second.monotonic, "{first:?} {second:?}");
    assert_eq!(Clock::default().read(second).instant, second.system);
}

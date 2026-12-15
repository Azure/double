//! Injected host readings for clock tests.

use std::time::{Duration, SystemTime};

use azure_double_ambient::HostTime;

/// 2026-01-01T00:00:00Z. No real host clock that runs these tests is set earlier.
pub fn start() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_hours(490_896)
}

/// A host reading with system time `system` and monotonic time `monotonic`.
pub fn host(system: SystemTime, monotonic: Duration) -> HostTime {
    HostTime { system, monotonic }
}

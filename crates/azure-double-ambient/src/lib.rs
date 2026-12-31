//! Test-controlled sources for the time, space, and randomness that Azure Double services read.
//!
//! Each named environment holds one source per condition. The clock and the location follow the
//! host by default, and the network address follows the caller's connection. The region starts
//! unset, and each environment draws its own seed. A test overrides a source for one environment
//! without changing the host or other environments, as
//! [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md)
//! defines.
//!
//! - [`Clock`] supplies the current instant. [`SystemClock`] is the only reader of the host
//!   clocks for service code, and the workspace's Clippy configuration rejects any other read of
//!   host time that doesn't state its reason.
//! - [`Space`] supplies the location, the Azure region, and the caller's network address.
//! - [`Randomness`] supplies generated identifiers from a seed. Anyone who knows the seed can
//!   predict every value, so keys and secrets come from the operating system's random source
//!   instead.
//!
//! [`ServiceClock`] is an instance's one service clock, kept as one entry in an `azure-double-state`
//! store. [Ambient sources](https://github.com/Azure/double/blob/main/docs/ambient-sources.md) describes each source and how to test with
//! it.

mod randomness;
mod service_clock;
mod space;
mod time;

pub use randomness::{Randomness, Sequence};
pub use service_clock::{Progress, ServiceClock, ServiceReading, StaleClock};
pub use space::{Location, Region, Space};
pub use time::{Clock, ClockMode, ClockReading, Deadline, HostTime, SystemClock};

//! Test-controlled sources for the time, space, and randomness that Azure Double services read.
//!
//! Each named environment owns one source per condition. A source follows the host by default,
//! and a test overrides it for one environment without changing the host or other environments,
//! as [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md)
//! defines.
//!
//! - [`Clock`] supplies the current instant. [`SystemClock`] is the one reader of the host
//!   clocks, and the workspace's Clippy configuration rejects any other read of host time.
//! - [`Space`] supplies the location, the Azure region, and the caller's network address.
//! - [`Randomness`] supplies generated identifiers from a seed. Anyone who knows the seed can
//!   predict every value, so keys and secrets come from the operating system's random source
//!   instead.

mod randomness;
mod space;
mod time;

pub use randomness::{Guid, Randomness};
pub use space::{Location, Region, Space};
pub use time::{Clock, ClockMode, ClockReading, Deadline, HostTime, SystemClock};

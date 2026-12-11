//! Reading the host clock directly, the C# `DateTime.UtcNow` habit.
// expect-lint: clippy::disallowed_methods

use std::time::{SystemTime, SystemTimeError, UNIX_EPOCH};

/// Returns the number of seconds since the Unix epoch.
///
/// # Errors
///
/// Returns an error when the host clock is set before the Unix epoch.
pub fn unix_seconds() -> Result<u64, SystemTimeError> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

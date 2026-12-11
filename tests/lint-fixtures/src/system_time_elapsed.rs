//! Counting from the Unix epoch, the C# `DateTimeOffset.ToUnixTimeSeconds` habit.
// expect-lint: clippy::disallowed_methods

use std::time::{SystemTimeError, UNIX_EPOCH};

/// Returns the number of seconds since the Unix epoch.
///
/// # Errors
///
/// Returns an error when the host clock is set before the Unix epoch.
pub fn unix_seconds() -> Result<u64, SystemTimeError> {
    Ok(UNIX_EPOCH.elapsed()?.as_secs())
}

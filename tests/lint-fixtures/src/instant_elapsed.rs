//! Measuring time since a stored start, the C# `Stopwatch.Elapsed` habit.
// expect-lint: clippy::disallowed_methods

use std::time::{Duration, Instant};

/// Returns how long ago `since` was.
#[must_use]
pub fn age(since: Instant) -> Duration {
    since.elapsed()
}

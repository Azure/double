//! Timing work with the host clock, the C# `Stopwatch` habit.
// expect-lint: clippy::disallowed_methods

use std::time::{Duration, Instant};

/// Runs `work` and returns how long it took.
pub fn time(work: impl FnOnce()) -> Duration {
    let start = Instant::now();
    work();
    start.elapsed()
}

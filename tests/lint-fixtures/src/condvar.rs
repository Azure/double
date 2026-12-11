//! A thread that waits for a signal, the C# `Monitor.Wait` habit.
// expect-lint: clippy::disallowed_types

use std::sync::Condvar;

/// Wakes a worker when work arrives.
#[derive(Debug, Default)]
pub struct WorkSignal {
    /// Notified when work arrives.
    pub arrived: Condvar,
}

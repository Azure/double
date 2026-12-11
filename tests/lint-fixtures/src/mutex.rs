//! Shared state behind a lock, the C# `lock` statement habit.
// expect-lint: clippy::disallowed_types

use std::sync::{Arc, Mutex};

/// A request counter shared between threads.
#[derive(Debug, Default)]
pub struct RequestCounter {
    /// The number of requests so far.
    pub count: Arc<Mutex<u64>>,
}

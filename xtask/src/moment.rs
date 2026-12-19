//! Real time on the host, for the tasks that measure it or wait for it.

use std::time::{Duration, Instant};

/// A moment of real time, which a benchmark measures between and a wait counts from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment(Instant);

impl Moment {
    #[expect(
        clippy::disallowed_methods,
        reason = "A benchmark or a process time limit measures real elapsed time, which no injected clock models."
    )]
    pub(crate) fn now() -> Self {
        Self(Instant::now())
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "A benchmark or a process time limit measures real elapsed time, which no injected clock models."
    )]
    pub(crate) fn elapsed(self) -> Duration {
        self.0.elapsed()
    }

    /// The time from this moment until `end`.
    pub(crate) fn until(self, end: Self) -> Duration {
        end.0.saturating_duration_since(self.0)
    }
}

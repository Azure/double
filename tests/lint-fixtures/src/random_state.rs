//! Drawing an unseeded random value, the C# `new Random()` habit.
// expect-lint: clippy::disallowed_methods

use std::hash::{BuildHasher, Hasher, RandomState};

/// Returns a new correlation number.
#[must_use]
pub fn correlation() -> u64 {
    RandomState::new().build_hasher().finish()
}

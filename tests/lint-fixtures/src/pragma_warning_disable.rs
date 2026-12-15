//! A warning silenced with `allow`, the C# `#pragma warning disable` habit.
// expect-lint: clippy::allow_attributes
// expect-lint: clippy::allow_attributes_without_reason

/// Returns the number of retries.
#[allow(clippy::must_use_candidate)]
pub fn retries() -> u32 {
    3
}

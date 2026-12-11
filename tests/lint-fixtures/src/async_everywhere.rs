//! Every function marked `async`, the C# `async Task` habit.
// expect-lint: clippy::unused_async

/// Returns the sum of two counts.
pub async fn add(left: u32, right: u32) -> u32 {
    left + right
}

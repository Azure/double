//! A helper hosted on a type, the C# static class habit.
// expect-lint: clippy::unused_self

/// Helpers for resource names.
#[derive(Debug)]
pub struct NameHelper;

impl NameHelper {
    /// Returns `name` in lower case.
    #[must_use]
    pub fn normalize(&self, name: &str) -> String {
        name.to_lowercase()
    }
}

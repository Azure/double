//! Panics used as exceptions, the C# `throw` habit.
// expect-lint: clippy::manual_assert
// expect-lint: clippy::missing_panics_doc
// expect-lint: clippy::unwrap_used

/// Parses a port number from configuration text.
#[must_use]
pub fn parse_port(text: &str) -> u16 {
    if text.is_empty() {
        panic!("the port is empty");
    }
    text.parse().unwrap()
}

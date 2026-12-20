//! Reading configuration from the process environment anywhere, the C#
//! `Environment.GetEnvironmentVariable` habit.
// expect-lint: clippy::disallowed_methods

/// Returns the port to listen on, or 8080.
#[must_use]
pub fn port() -> u16 {
    std::env::var("PORT")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(8080)
}

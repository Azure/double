//! A singleton set on first use, the C# `Lazy<T>` singleton habit.
// expect-lint: clippy::disallowed_types

use std::sync::OnceLock;

/// The connection string, set once for the whole process.
pub static CONNECTION_STRING: OnceLock<String> = OnceLock::new();

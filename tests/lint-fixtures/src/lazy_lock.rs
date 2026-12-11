//! A static computed on first access, the C# static constructor habit.
// expect-lint: clippy::disallowed_types

use std::sync::LazyLock;

/// The default region, computed on first access.
pub static DEFAULT_REGION: LazyLock<String> = LazyLock::new(|| String::from("westus"));

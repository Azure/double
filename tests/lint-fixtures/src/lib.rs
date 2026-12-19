//! Code written with patterns carried over from other languages.
//!
//! Each module is a fixture for `cargo xtask lint-fixtures`, which runs Clippy
//! with the workspace lint configuration. A fixture names every lint it expects
//! on its own `// expect-lint:` line, and the check fails when Clippy reports a
//! different set.

pub mod async_everywhere;
pub mod clone_habit;
pub mod condvar;
pub mod console_logging;
pub mod environment_variable;
pub mod exceptions;
pub mod folder_per_namespace;
pub mod guid_by_hand;
pub mod instant_elapsed;
pub mod instant_now;
pub mod lazy_lock;
pub mod mode_flags;
pub mod mutex;
pub mod namespace_mirror;
pub mod naming;
pub mod nullable;
pub mod once_lock;
pub mod pragma_warning_disable;
pub mod random_state;
pub mod rw_lock;
pub mod static_helper;
pub mod system_time_elapsed;
pub mod system_time_now;
pub mod to_string;
pub mod unit_error;

//! One folder per namespace with a `mod.rs` file, the C# folder habit.
// expect-lint: clippy::mod_module_files

/// A queue name.
#[derive(Debug)]
pub struct QueueName(pub String);

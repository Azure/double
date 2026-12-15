//! Cloning to satisfy the borrow checker, the C# reference-copy habit.
// expect-lint: clippy::clone_on_ref_ptr
// expect-lint: clippy::implicit_clone

use std::sync::Arc;

/// Returns a second handle to a shared name.
#[must_use]
pub fn share(name: &Arc<String>) -> Arc<String> {
    name.clone()
}

/// Returns the name and a copy of it.
#[must_use]
pub fn duplicate(name: String) -> (String, String) {
    let copy = name.to_owned();
    (name, copy)
}

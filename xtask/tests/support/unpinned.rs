//! This repository's service registry for a small test workspace, which has no operations
//! snapshot.

/// `registry` without its spec pins, keeping the names that the client pages read.
pub(crate) fn without_pins(registry: &str) -> String {
    let mut pin = false;
    let mut unpinned = String::new();
    for line in registry.lines() {
        pin = line == "    spec:" || pin && line.starts_with("      ");
        if !pin {
            unpinned.push_str(line);
            unpinned.push('\n');
        }
    }
    unpinned
}
